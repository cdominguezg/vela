// Pure helper for the windowed channel list: given the scroll position it says
// which rows to render and how to place them so the scrollbar spans the full list.

export interface WindowRange {
  /** Index of the first rendered row (inclusive). */
  start: number;
  /** Index after the last rendered row (exclusive). */
  end: number;
  /** Vertical offset of the first rendered row, in pixels. */
  offsetTop: number;
  /** Height of the whole list, in pixels. */
  totalHeight: number;
}

export function visibleRange(
  scrollTop: number,
  viewportHeight: number,
  rowHeight: number,
  count: number,
  overscan = 6,
): WindowRange {
  if (count === 0 || rowHeight <= 0) return { start: 0, end: 0, offsetTop: 0, totalHeight: 0 };
  const firstVisible = Math.floor(Math.max(0, scrollTop) / rowHeight);
  const visibleRows = Math.ceil(Math.max(0, viewportHeight) / rowHeight);
  const end = Math.min(count, firstVisible + visibleRows + overscan);
  // A scroll position beyond a shrunken list must not produce an inverted range.
  const start = Math.min(end, Math.max(0, firstVisible - overscan));
  return { start, end, offsetTop: start * rowHeight, totalHeight: count * rowHeight };
}

/** Scroll offset that keeps `index` inside the viewport, moving as little as possible. */
export function scrollTopToReveal(
  index: number,
  scrollTop: number,
  viewportHeight: number,
  rowHeight: number,
): number {
  const rowTop = index * rowHeight;
  const rowBottom = rowTop + rowHeight;
  if (rowTop < scrollTop) return rowTop;
  if (rowBottom > scrollTop + viewportHeight) return rowBottom - viewportHeight;
  return scrollTop;
}
