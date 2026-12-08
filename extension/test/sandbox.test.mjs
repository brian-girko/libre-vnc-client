import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import crypto from 'node:crypto';
import net from 'node:net';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';

const require = createRequire(import.meta.url);
const script = readFileSync(new URL('../v1/core/ws-to-tls/ws-to-tls.js', import.meta.url), 'utf8');

// Replicates the com.add0n.node host recipe (host.js): the bridge script runs
// in a bare vm context whose globals are only {version, env, push, close,
// setTimeout, args, permission-gated require, connect}. No setInterval, no
// console, no process — anything the script reaches for beyond this list
// throws inside the host and kills the session.
function startSandboxedBridge(options, scriptText = script) {
  const pushes = [];
  const sessions = [];
  const sandbox = {
    version: 'test-host',
    env: {},
    push: msg => pushes.push(msg),
    close: () => {},
    setTimeout,
    args: [options],
    require: name => ['net', 'crypto', 'node:buffer'].includes(name) ? require(name) : null,
    connect: handle => sessions.push(handle)
  };
  new vm.Script(scriptText).runInContext(vm.createContext(sandbox));
  return {
    pushes,
    // Mirrors the host's post-message routing: every session handler gets the
    // data. Used to deliver {cmd:'disconnect'} so the bridge server closes
    // and the test process can exit.
    postMessage: data => {
      for (const handle of sessions) {
        handle(data);
      }
    }
  };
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

function openTunnel(port, path) {
  return new Promise((resolve, reject) => {
    const socket = net.createConnection({host: '127.0.0.1', port});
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

    socket.on('data', chunk => {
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

    socket.on('error', error => {
      clearTimeout(timer);
      reject(error);
    });
  });
}

function readFrames(socket, onFrame) {
  let buf = Buffer.alloc(0);
  socket.on('data', chunk => {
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
    await new Promise(resolve => setTimeout(resolve, 25));
  }
  throw new Error('Condition not met in time');
}

test('the bridge script survives the host vm sandbox and tunnels data', async t => {
  const echo = net.createServer(sock => sock.pipe(sock));
  await new Promise(resolve => echo.listen(0, '127.0.0.1', resolve));
  // Cleanup must not depend on hook order and must never wait on a live
  // connection: close listeners, drop connections, then move on.
  t.after(() => {
    echo.closeAllConnections?.();
    echo.close();
  });

  const bridge = startSandboxedBridge({
    wsHost: '127.0.0.1',
    wsPort: 0,
    token: 'sandbox-token',
    allowedOrigins: [],
    debug: true
  });
  t.after(async () => {
    // Route the disconnect through the sandbox session handlers, exactly like
    // a post-message from the extension would, so the server closes.
    bridge.postMessage({cmd: 'disconnect'});
    await waitFor(() => bridge.pushes.some(p => p.cmd === 'disconnected'), 2000)
      .catch(() => {});
  });

  await waitFor(() => bridge.pushes.some(p => p.cmd === 'connected'));
  const connected = bridge.pushes.find(p => p.cmd === 'connected');

  const socket = await openTunnel(connected.port, '/sandbox-token');
  t.after(() => socket.destroy());

  const frames = [];
  readFrames(socket, (opcode, payload) => frames.push({opcode, payload}));

  socket.write(maskFrame(0x1, Buffer.from(JSON.stringify({
    op: 'open',
    host: '127.0.0.1',
    port: echo.address().port,
    secure: false
  }))));

  await waitFor(() => frames.some(f => f.opcode === 0x1
    && JSON.parse(f.payload.toString('utf8')).op === 'ready'));

  // Binary payloads must round-trip: the dial must have attached its data
  // listeners, which is exactly what the old setInterval threw away.
  socket.write(maskFrame(0x2, Buffer.from('hello')));
  await waitFor(() => frames.some(f => f.opcode === 0x2
    && f.payload.toString('utf8') === 'hello'));

  // The self-rescheduling stats ticker must run inside the sandbox too.
  await waitFor(() => bridge.pushes.some(p => p.cmd === 'stats'));

  assert.ok(!bridge.pushes.some(p => p.type === 'exception'),
    'the sandbox pushed an exception: '
      + JSON.stringify(bridge.pushes.filter(p => p.type === 'exception')));
});

// The host hands the sandbox its own real modules (host.js:
// require: name => permissions.includes(name) ? require(name) : null), so
// socket latency options behave exactly like plain Node. The extension's
// bridge relies on setNoDelay() — the method, not the noDelay connect
// option, which tls.connect() silently drops on most Node versions
// (nodejs/node#62003) and which only exists since v16.15/v17.7. This probe
// guards the passthrough assumption: real net.Sockets inside the vm context
// expose a callable setNoDelay and survive calling it.
test('the sandbox require hands out real sockets with a working setNoDelay', async t => {
  const probe = `
    const net = require('net');
    let server;
    server = net.createServer(sock => {
      push({cmd: 'server-socket', callable: typeof sock.setNoDelay === 'function'});
      try {
        sock.setNoDelay(true);
        push({cmd: 'server-setnodelay', applied: true});
      }
      catch (e) {
        push({cmd: 'server-setnodelay', applied: false, error: String(e && e.message || e)});
      }
      sock.end();
    });
    server.listen(0, '127.0.0.1', () => {
      const dial = net.connect({host: '127.0.0.1', port: server.address().port}, () => {
        push({cmd: 'dial-socket', callable: typeof dial.setNoDelay === 'function'});
        try {
          dial.setNoDelay(true);
          push({cmd: 'dial-setnodelay', applied: true});
        }
        catch (e) {
          push({cmd: 'dial-setnodelay', applied: false, error: String(e && e.message || e)});
        }
        dial.end();
      });
      dial.on('error', e => push({cmd: 'dial-error', error: String(e && e.message || e)}));
    });
    connect(msg => {
      if (msg.cmd === 'disconnect') {
        server.close();
      }
    });
  `;
  const bridge = startSandboxedBridge({
    wsHost: '127.0.0.1',
    wsPort: 0,
    token: 'probe-token'
  }, probe);
  t.after(() => {
    bridge.postMessage({cmd: 'disconnect'});
  });

  await waitFor(() => bridge.pushes.some(p => p.cmd === 'server-setnodelay'
    || p.type === 'exception'));
  await waitFor(() => bridge.pushes.some(p => p.cmd === 'dial-setnodelay'
    || p.type === 'exception'));

  assert.ok(!bridge.pushes.some(p => p.type === 'exception'),
    'the sandbox pushed an exception: '
      + JSON.stringify(bridge.pushes.filter(p => p.type === 'exception')));
  for (const expected of ['server-socket', 'server-setnodelay', 'dial-socket', 'dial-setnodelay']) {
    const push = bridge.pushes.find(p => p.cmd === expected);
    assert.ok(push, `missing probe result: ${expected}`);
    assert.ok(push.callable !== undefined ? push.callable : push.applied,
      `probe result not successful: ${JSON.stringify(push)}`);
  }
});

// The probe proves the passthrough provides a callable setNoDelay; these
// source assertions pin the call sites so the latency optimization cannot
// silently regress (it cannot be observed from JS at runtime — Node exposes
// no way to read TCP_NODELAY back).
test('the bridge applies setNoDelay on both legs inside the connect callbacks', () => {
  const bridge = readFileSync(new URL('../v1/core/ws-to-tls/ws-to-tls.js', import.meta.url), 'utf8');
  assert.match(bridge, /const applyNoDelay = \(\) => \{/);
  // Both dial callbacks apply it before reporting ready to the extension.
  assert.match(bridge, /conn\.upstream = net\.connect\(sockOpts, \(\) => \{\s*applyNoDelay\(\);/);
  assert.match(bridge, /conn\.upstream = tls\.connect\(sockOpts, \(\) => \{\s*applyNoDelay\(\);/);
  // The accepted browser socket gets it at connection time.
  assert.match(bridge, /sock\.setNoDelay\(true\);/);
});
