(() => {
  const emit = (name, detail) => {
    window.dispatchEvent(new CustomEvent(name, { detail }));
  };

  window.setConnectionState = (state) => emit('vnc-state', state);
  window.setServerName = (name) => emit('vnc-server-name', name);
  window.notifyError = (message) => emit('vnc-error', String(message));
  window.notifyClipboard = (text) => emit('vnc-clipboard', String(text));
  window.notifyClipboardEncoding = (encoding) => emit('vnc-clipboard-encoding', String(encoding));
  window.notifyBell = () => emit('vnc-bell');
  window.notifyDisplayMode = (mode) => emit('vnc-display-mode', String(mode));
  window.notifyDisplayCapabilities = (grayscale, tight, jpeg, ready) => emit('vnc-display-capabilities', {
    grayscale: Boolean(grayscale),
    tight: Boolean(tight),
    jpeg: Boolean(jpeg),
    ready: Boolean(ready)
  });
  window.notifyDisplayWarning = (message) => emit('vnc-display-warning', String(message));
  window.notifyDisplayHint = (message) => emit('vnc-display-hint', String(message));
  window.notifyDisplaySwitching = (switching) => emit('vnc-display-switching', Boolean(switching));
  window.notifyQualityLevel = (level) => emit('vnc-quality-level', Number(level));
})();
