export const MIN_ZOOM = 0.5;
export const MAX_ZOOM = 4;
export const ZOOM_STEPS = Object.freeze([0.5, 0.75, 1, 1.25, 1.5, 2, 3, 4]);

export function clampZoom(value) {
  const zoom = Number(value);
  if (!Number.isFinite(zoom)) {
    return 1;
  }
  return Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, zoom));
}

export function nextZoom(current, direction) {
  const zoom = clampZoom(current);
  if (direction > 0) {
    return ZOOM_STEPS.find(step => step > zoom + 0.001) ?? MAX_ZOOM;
  }
  return [...ZOOM_STEPS].reverse().find(step => step < zoom - 0.001) ?? MIN_ZOOM;
}

export function fitScale(containerWidth, containerHeight, canvasWidth, canvasHeight) {
  if (containerWidth <= 0 || containerHeight <= 0 || canvasWidth <= 0 || canvasHeight <= 0) {
    return 1;
  }
  return Math.min(containerWidth / canvasWidth, containerHeight / canvasHeight);
}

export function zoomDimensions({
  containerWidth,
  containerHeight,
  canvasWidth,
  canvasHeight,
  zoom = 1
}) {
  const scale = fitScale(containerWidth, containerHeight, canvasWidth, canvasHeight) * clampZoom(zoom);
  return {
    width: Math.max(1, Math.round(canvasWidth * scale)),
    height: Math.max(1, Math.round(canvasHeight * scale))
  };
}

export function formatZoom(value) {
  return `${Math.round(clampZoom(value) * 100)}%`;
}
