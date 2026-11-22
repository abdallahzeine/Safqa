/** Print once React has painted the print-area (double rAF = after the next paint). */
export function printAfterPaint(): void {
  requestAnimationFrame(() => {
    requestAnimationFrame(() => window.print());
  });
}
