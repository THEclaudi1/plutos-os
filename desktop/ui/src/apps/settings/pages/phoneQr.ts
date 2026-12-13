// The card's two pure helpers (no page, no bridge), so a test can load them.

/** The white border a scanner needs round the squares, in squares. */
export const QUIET = 4;

/** "4:32" for 272 seconds. */
export function clock(secs: number): string {
  const s = Math.max(0, Math.floor(secs));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

/** The QR's dark squares as one SVG path, a run of squares in a row at a time. */
export function qrPath(rows: string[]): string {
  const parts: string[] = [];
  rows.forEach((row, y) => {
    let x = 0;
    while (x < row.length) {
      if (row[x] !== "1") {
        x += 1;
        continue;
      }
      let end = x;
      while (end < row.length && row[end] === "1") end += 1;
      parts.push(`M${x + QUIET} ${y + QUIET}h${end - x}v1h${x - end}z`);
      x = end;
    }
  });
  return parts.join("");
}

