// ws-bridge-client.mjs — boots the ws->tls bridge script (core/ws-to-tls/
// ws-to-tls.js) inside the com.add0n.node sandbox, so the extension gets a
// local WebSocket->TCP dial proxy without any user-launched process. The
// bridge script is mode-3 ready: it self-detects the sandbox's push/connect/
// args globals, starts the server with args[0] and pushes {cmd:'connected',
// port, token, url} once listening.
//
// Boot: one native port, a postMessage boot frame
// {uuid, permissions, args, script}. For the bridge only self pushes matter
// ({cmd:'connected'|'log'|'disconnected'}, unwrapped); boot resolves when the
// connected push hands over the ws:// url, and startWsTlsBridge() then keeps
// the port alive for the lifetime of the bridge. The sandbox requires net/
// crypto/node:buffer permissions to run the bridge's server code.

'use strict';

const NATIVE_HOST = 'com.add0n.node';
const BOOT_TIMEOUT = 15000;
// ws-to-tls requires net/tls, crypto and Buffer; 'tls' lives behind the net
// permission in com.add0n.node.
const PERMISSIONS = ['net', 'crypto', 'node:buffer'];

async function loadBridgeScript() {
  const response = await fetch(chrome.runtime.getURL('core/ws-to-tls/ws-to-tls.js'));
  if (!response.ok) {
    throw new Error('failed to load core/ws-to-tls/ws-to-tls.js: ' + response.status);
  }
  return response.text();
}

// Starts the embedded bridge. Resolves {url, detach()} where url is the
// ws://127.0.0.1:<port>/<token> endpoint the client passes to WASM connect(). Events the
// caller wants to see (bridge logs, unexpected shutdowns) go through the
// optional onEvent callback; detach() drops the native port, which takes the
// sandbox (and with it the bridging server) down.
async function startWsTlsBridge(options = {}) {
  const script = await loadBridgeScript();
  const onEvent = typeof options === 'function' ? options : options.onEvent;
  const token = typeof options === 'object' && options.token
    ? String(options.token)
    : crypto.randomUUID();
  const allowedOrigins = typeof options === 'object' && Array.isArray(options.allowedOrigins)
    ? options.allowedOrigins.map(String)
    : [];
  // debug: true makes the bridge push a log line for every dial attempt,
  // upgrade and upstream error; used when the client's debug logging is on.
  const debug = typeof options === 'object' && options.debug === true;
  const bridgeArgs = [{
    wsHost: '127.0.0.1',
    wsPort: 0,
    token,
    allowedOrigins,
    debug
  }];
  const report = (msg) => {
    if (typeof onEvent === 'function') {
      try {
        onEvent(msg);
      }
      catch {
        /* observer errors must not kill the bridge */
      }
    }
  };
  return new Promise((resolve, reject) => {
    let port;
    try {
      port = chrome.runtime.connectNative(NATIVE_HOST);
    }
    catch (e) {
      reject(new Error('Native client is not available (' + (e?.message || e) + ')'));
      return;
    }
    const uuid = crypto.randomUUID();
    let session = false;
    let settled = false;
    // Pre-connected pushes buffered until the caller has the handle, so no
    // early log line is lost.
    const events = [];

    const timer = setTimeout(() => {
      if (session || settled) {
        return;
      }
      settled = true;
      try {
        port.disconnect();
      }
      catch {}
      reject(new Error('ws bridge did not start in time'));
    }, BOOT_TIMEOUT);

    const finish = (fn, value) => {
      if (settled) {
        return;
      }
      settled = true;
      clearTimeout(timer);
      fn(value);
    };

    port.onMessage.addListener(msg => {
      if (!msg || typeof msg !== 'object') {
        return;
      }
      // The host reports sandbox exceptions ({type:'exception', error}) on
      // the same channel. They used to vanish silently, which is exactly how
      // a broken bridge script (e.g. setInterval is not defined) presented as
      // a mystery timeout. Boot-stage exceptions reject the boot; later ones
      // kill the session, because the host drops the uuid session on an
      // uncaught exception and the bridge can never recover.
      if (msg.type === 'exception') {
        if (!session) {
          finish(reject, new Error(msg.error || 'The native host failed to run the bridge script'));
          try {
            port.disconnect();
          }
          catch {}
          return;
        }
        report({kind: 'down', message: msg.error || 'Native host exception'});
        return;
      }
      if (!session) {
        if (msg.cmd === 'connected') {
          session = true;
          resolve({
            url: msg.url,
            detach: () => {
              session = false;
              try {
                port.disconnect();
              }
              catch {}
            }
          });
          events.splice(0).forEach(report);
        }
        else if (msg.cmd === 'disconnected') {
          finish(reject, new Error(msg.message || 'bridge failed to start'));
          try {
            port.disconnect();
          }
          catch {}
        }
        else {
          // pre-connected log noise: report only once the caller is live
          events.push(msg);
        }
        return;
      }
      if (msg.cmd === 'log') {
        report({kind: 'log', message: msg.message});
      }
      else if (msg.cmd === 'stats') {
        report({kind: 'stats', down: Number(msg.down) || 0, up: Number(msg.up) || 0});
      }
      else if (msg.cmd === 'disconnected') {
        report({kind: 'down', message: msg.message || 'bridge stopped'});
      }
    });

    port.onDisconnect.addListener(() => {
      const message = chrome.runtime.lastError?.message || 'Native client disconnected';
      if (!session) {
        finish(reject, new Error(message));
      }
      else {
        report({kind: 'down', message});
      }
    });

    try {
      port.postMessage({
        uuid,
        permissions: PERMISSIONS,
        args: bridgeArgs,
        script
      });
    }
    catch (e) {
      finish(reject, new Error('Failed to talk to the native client (' + (e?.message || e) + ')'));
    }
  });
}

// Cheap availability probe: the host answers a single 'version' message
// without booting a sandbox script. Resolves {installed, version, error} and
// never throws. The timeout matters: an installed-but-stuck host must not
// hold the client's startup forever. detectWsTlsBridge() below stays the
// authoritative readiness check for the setup dialog, because it proves the
// bridge actually boots.
const HOST_PROBE_TIMEOUT = 3000;

function detectNativeHost() {
  return new Promise(resolve => {
    let settled = false;
    const finish = result => {
      if (settled) {
        return;
      }
      settled = true;
      clearTimeout(timer);
      resolve(result);
    };
    const timer = setTimeout(() => finish({
      installed: false,
      version: '',
      error: 'Native client did not answer in time'
    }), HOST_PROBE_TIMEOUT);
    try {
      chrome.runtime.sendNativeMessage(NATIVE_HOST, {cmd: 'version'}, response => {
        const error = chrome.runtime.lastError;
        if (error || !response) {
          finish({
            installed: false,
            version: '',
            error: error?.message || 'Native client is not available'
          });
          return;
        }
        finish({
          installed: true,
          version: String(response.version || response || ''),
          error: ''
        });
      });
    }
    catch (e) {
      finish({installed: false, version: '', error: e?.message || String(e)});
    }
  });
}

// One-shot probe (diagnostics style boot): fresh port, wait for the connected
// push, disconnect. Resolves {installed, error}, never throws.
async function detectWsTlsBridge() {
  try {
    const script = await loadBridgeScript();
    await new Promise((resolve, reject) => {
      const uuid = crypto.randomUUID();
      let p;
      try {
        p = chrome.runtime.connectNative(NATIVE_HOST);
      }
      catch (e) {
        reject(new Error(e?.message || String(e)));
        return;
      }
      let done = false;
      const finish = (fn, value) => {
        if (done) {
          return;
        }
        done = true;
        clearTimeout(timer);
        try {
          p.disconnect();
        }
        catch {}
        fn(value);
      };
      const timer = setTimeout(() => {
        finish(reject, new Error('Native client did not start in time'));
      }, BOOT_TIMEOUT);
      p.onMessage.addListener(msg => {
        if (msg && msg.cmd === 'disconnected') {
          finish(reject, new Error(msg.message || 'Native client failed to start'));
        }
        else if (msg && msg.cmd === 'connected') {
          finish(resolve, msg);
        }
      });
      p.onDisconnect.addListener(() => {
        finish(reject, new Error(chrome.runtime.lastError?.message || 'Native client is not available'));
      });
      try {
        p.postMessage({
          uuid,
          permissions: PERMISSIONS,
          args: [{wsHost: '127.0.0.1', wsPort: 0, token: crypto.randomUUID()}],
          script
        });
      }
      catch (e) {
        finish(reject, new Error('Failed to talk to the native client (' + (e?.message || e) + ')'));
      }
    });
    return {installed: true, error: ''};
  }
  catch (e) {
    return {installed: false, error: e?.message || String(e)};
  }
}

export {startWsTlsBridge, detectNativeHost, detectWsTlsBridge};
