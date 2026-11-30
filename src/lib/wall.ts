/**
 * Video wall layout, the same as Kaleido Sage's Video Wall: the videos fill
 * the rows from the top left, row by row. Rows is never more than the
 * videos; the columns are as many as the fullest row needs. A last row with
 * fewer videos than columns is centered.
 */

export type WallCell = { x: number; y: number; width: number; height: number };

/** The grid for `count` videos and `rows` asked for: the rows and columns that it really has. */
export function wallGrid(count: number, rows: number) {
  if (count <= 0) return { rows: 0, columns: 0 };
  const asked = Math.min(count, Math.max(1, Math.round(rows)));
  const columns = Math.ceil(count / asked);
  return { rows: Math.ceil(count / columns), columns };
}

/** The cells of `count` videos in a `width` by `height` area, in video order, origin at the top left. */
export function wallCells(count: number, rows: number, width: number, height: number): WallCell[] {
  const grid = wallGrid(count, rows);
  if (grid.rows === 0) return [];
  const cellWidth = width / grid.columns;
  const cellHeight = height / grid.rows;
  const cells: WallCell[] = [];
  for (let index = 0; index < count; index++) {
    const row = Math.floor(index / grid.columns);
    const column = index % grid.columns;
    const inRow = Math.min(grid.columns, count - row * grid.columns);
    const shift = ((grid.columns - inRow) * cellWidth) / 2;
    cells.push({
      x: shift + column * cellWidth,
      y: row * cellHeight,
      width: cellWidth,
      height: cellHeight,
    });
  }
  return cells;
}
