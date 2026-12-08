// Global bridge configuration: how this extension reaches the VNC server.
//
// Two methods share the same dial protocol (core/ws-to-tls/ws-to-tls.js):
//   native  the com.add0n.node host runs the ws->TCP bridge on this machine
//   remote  the client dials a bridge running on another machine
//
// The choice is machine-wide, not per profile: a VNC profile stores what to
// connect to, while the bridge stores how this browser can reach it. Remote
// URLs need a host permission, so the origin mapping lives here too: Chrome's
// permission patterns only accept http(s), so ws maps to http and wss to
// https.

export const BRIDGE_MODES = Object.freeze({
  native: 'native',
  remote: 'remote'
});

export const BRIDGE_STORAGE_KEYS = Object.freeze({
  mode: 'bridgeMode',
  remoteUrl: 'bridgeRemoteUrl'
});

export function normalizeBridgeMode(value) {
  return value === BRIDGE_MODES.remote ? BRIDGE_MODES.remote : BRIDGE_MODES.native;
}

// Parses a user-entered bridge URL. Returns {url, origin, secure, pattern} or
// null when the text is not a usable ws:// or wss:// URL.
export function parseBridgeUrl(value) {
  const url = typeof value === 'string' ? value.trim() : '';
  if (!/^wss?:\/\//i.test(url)) {
    return null;
  }
  let parsed;
  try {
    parsed = new URL(url);
  }
  catch {
    return null;
  }
  if ((parsed.protocol !== 'ws:' && parsed.protocol !== 'wss:') || !parsed.hostname) {
    return null;
  }
  const secure = parsed.protocol === 'wss:';
  const origin = `${secure ? 'https' : 'http'}://${parsed.host}`;
  return {
    url,
    origin,
    secure,
    pattern: `${origin}/*`
  };
}
