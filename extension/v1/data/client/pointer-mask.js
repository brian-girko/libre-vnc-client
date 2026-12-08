export function toRfbButtonMask(browserButtons) {
  const buttons = Number.isInteger(browserButtons) ? browserButtons : 0;
  let mask = 0;
  if (buttons & 1) mask |= 1;
  if (buttons & 2) mask |= 4;
  if (buttons & 4) mask |= 2;
  return mask & 0xff;
}
