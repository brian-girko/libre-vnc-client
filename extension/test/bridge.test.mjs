import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import net from 'node:net';
import test from 'node:test';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const { startWsBridge } = require('../v1/core/ws-to-tls/ws-to-tls.js');

const token = 'test-bridge-token';
const allowedOrigin = 'chrome-extension://test-extension-id';

function upgrade(port, path, origin) {
  return new Promise((resolve, reject) => {
    const socket = net.createConnection({ host: '127.0.0.1', port });
    const key = crypto.randomBytes(16).toString('base64');
    let response = '';
    const timer = setTimeout(() => {
      socket.destroy();
      reject(new Error('Timed out waiting for the bridge handshake'));
    }, 3000);

    socket.on('connect', () => {
      const headers = [
        `GET ${path} HTTP/1.1`,
        'Host: 127.0.0.1',
        'Upgrade: websocket',
        'Connection: Upgrade',
        `Sec-WebSocket-Key: ${key}`,
        'Sec-WebSocket-Version: 13'
      ];
      if (origin !== undefined) {
        headers.push(`Origin: ${origin}`);
      }
      socket.write(`${headers.join('\r\n')}\r\n\r\n`);
    });

    socket.on('data', (chunk) => {
      response += chunk.toString('latin1');
      const end = response.indexOf('\r\n\r\n');
      if (end !== -1) {
        clearTimeout(timer);
        socket.destroy();
        resolve(response.slice(0, response.indexOf('\r\n')));
      }
    });

    socket.on('error', (error) => {
      clearTimeout(timer);
      reject(error);
    });
  });
}

// Opens a WebSocket tunnel that stays connected, for tests that exchange
// frames after the handshake instead of stopping at the 101 response.
function openTunnel(port, path) {
  return new Promise((resolve, reject) => {
    const socket = net.createConnection({ host: '127.0.0.1', port });
    let response = '';
    const timer = setTimeout(() => {
      socket.destroy();
      reject(new Error('Timed out waiting for the bridge handshake'));
    }, 3000);

    socket.on('connect', () => {
      const key = crypto.randomBytes(16).toString('base64');
      socket.write([
        `GET ${path} HTTP/1.1`,
        'Host: 127.0.0.1',
        'Upgrade: websocket',
        'Connection: Upgrade',
        `Sec-WebSocket-Key: ${key}`,
        'Sec-WebSocket-Version: 13'
      ].join('\r\n') + '\r\n\r\n');
    });

    socket.on('data', (chunk) => {
      response += chunk.toString('latin1');
      const end = response.indexOf('\r\n\r\n');
      if (end !== -1) {
        clearTimeout(timer);
        if (/^HTTP\/1\.1 101 /.test(response)) {
          socket.removeAllListeners('data');
          resolve(socket);
        }
        else {
          socket.destroy();
          reject(new Error('The bridge refused the upgrade'));
        }
      }
    });

    socket.on('error', (error) => {
      clearTimeout(timer);
      reject(error);
    });
  });
}

function maskFrame(opcode, payload) {
  const header = Buffer.alloc(2);
  const mask = crypto.randomBytes(4);
  const masked = Buffer.from(payload);
  for (let i = 0; i < masked.length; i++) {
    masked[i] ^= mask[i & 3];
  }
  header[0] = 0x80 | opcode;
  header[1] = 0x80 | payload.length;
  return Buffer.concat([header, mask, masked]);
}

function readFrames(socket, onFrame) {
  let buf = Buffer.alloc(0);
  socket.on('data', (chunk) => {
    buf = Buffer.concat([buf, chunk]);
    while (buf.length >= 2) {
      const opcode = buf[0] & 0x0f;
      let len = buf[1] & 0x7f;
      let offset = 2;
      if (len === 126) {
        if (buf.length < 4) {
          return;
        }
        len = buf.readUInt16BE(2);
        offset = 4;
      }
      if (buf.length < offset + len) {
        return;
      }
      onFrame(opcode, buf.slice(offset, offset + len));
      buf = buf.slice(offset + len);
    }
  });
}

async function waitFor(predicate, timeoutMs = 5000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (predicate()) {
      return;
    }
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
  throw new Error('Condition not met in time');
}

test('bridge requires its token and exact origin allowlist', async (t) => {
  const bridge = await startWsBridge({
    wsHost: '127.0.0.1',
    wsPort: 0,
    token,
    allowedOrigins: [allowedOrigin],
    log: () => {}
  });
  t.after(async () => bridge.close());

  assert.match(await upgrade(bridge.port, `/${token}`, allowedOrigin), /^HTTP\/1\.1 101 /);
  assert.match(await upgrade(bridge.port, `/${token}`, 'https://attacker.example'), /^HTTP\/1\.1 403 /);
  assert.match(await upgrade(bridge.port, `/${token}`, undefined), /^HTTP\/1\.1 403 /);
  assert.match(await upgrade(bridge.port, '/wrong-token', allowedOrigin), /^HTTP\/1\.1 403 /);
});

test('bridge generates a token by default', async (t) => {
  const bridge = await startWsBridge({
    wsHost: '127.0.0.1',
    wsPort: 0,
    log: () => {}
  });
  t.after(async () => bridge.close());

  assert.equal(typeof bridge.token, 'string');
  assert.ok(bridge.token.length >= 32);
  assert.equal(bridge.url, `ws://127.0.0.1:${bridge.port}/${bridge.token}`);
  assert.match(await upgrade(bridge.port, '/wrong-token', undefined), /^HTTP\/1\.1 403 /);
  assert.match(await upgrade(bridge.port, `/${bridge.token}`, undefined), /^HTTP\/1\.1 101 /);
});

test('bridge pushes per-second tunnel byte stats', async (t) => {
  const echo = net.createServer((sock) => sock.pipe(sock));
  await new Promise((resolve) => echo.listen(0, '127.0.0.1', resolve));
  t.after(() => new Promise((resolve) => echo.close(resolve)));

  const samples = [];
  const bridge = await startWsBridge({
    wsHost: '127.0.0.1',
    wsPort: 0,
    onStats: (down, up) => samples.push({ down, up })
  });
  t.after(async () => bridge.close());

  const socket = await openTunnel(bridge.port, `/${bridge.token}`);
  t.after(() => socket.destroy());
  const control = [];
  readFrames(socket, (opcode, payload) => {
    if (opcode === 0x1) {
      control.push(payload.toString('utf8'));
    }
  });

  socket.write(maskFrame(0x1, Buffer.from(JSON.stringify({
    op: 'open',
    host: '127.0.0.1',
    port: echo.address().port,
    secure: false
  }))));
  await waitFor(() => control.some((text) => {
    try {
      return JSON.parse(text).op === 'ready';
    }
    catch {
      return false;
    }
  }));

  socket.write(maskFrame(0x2, Buffer.from('hello')));
  await waitFor(() => samples.length > 0);
  assert.ok(samples[0].up >= 5, `expected upload bytes in stats, got ${samples[0].up}`);
  assert.ok(samples[0].down >= 5, `expected download bytes in stats, got ${samples[0].down}`);
  // Drop the tunnel before the after hooks run so neither close waits on it.
  socket.destroy();
  await new Promise((resolve) => setTimeout(resolve, 20));
});
