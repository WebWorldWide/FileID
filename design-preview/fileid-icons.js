// Each mark occupies a 32 × 32 cell in media/fileid-marks.svg.
const marks = ["Library", "Favorites", "People", "Search & Moments", "Deep Analyze", "Chat",
  "Best Takes", "Duplicates", "Organize Folders", "File Tools", "Settings"];

function mark(name) {
  const offset = marks.indexOf(name) * 100 / (marks.length - 1);
  return `<span class="mark" aria-hidden="true" style="background-position:${offset}% center"></span>`;
}
