// Detect file paths in agent output so they can be opened from the chat.
//
// The agent names files in several ways: a bare absolute path, a `~/` path, or
// a path relative to the workspace. Photocraft writes to ~/Pictures, so
// absolute and home-relative forms matter as much as workspace-relative ones.

const EXTENSIONS =
  "png|jpe?g|gif|webp|svg|bmp|tiff?|pdf|txt|md|csv|json|ya?ml|log|mp4|webm|mp3|wav";

/**
 * A quoted `~/` or absolute path with no extension, which is almost always a
 * directory the agent is pointing at (`~/Documents`, `~/Pictures`).
 *
 * Only quoted forms are matched: an unquoted bare word would collide with
 * ordinary prose and with things like `and/or`.
 */
const QUOTED_DIR_PATTERN = new RegExp(
  `[\`"']((?:~/|/)(?:[^\`"'\s]+/)*[^\`"'\s.]+)[\`"']`,
  "g",
);

/**
 * Matches an absolute or `~/` path ending in a known extension.
 *
 * Two forms are tried: an unquoted path with no spaces, and a path wrapped in
 * backticks or quotes, which may contain spaces (`~/Pictures/a b.png`).
 */
const QUOTED_PATTERN = new RegExp(
  `[\`"']((?:~/|/)[^\`"']+?\\.(?:${EXTENSIONS}))[\`"']`,
  "gi",
);
const BARE_PATTERN = new RegExp(
  `(?:^|[\\s("'\\[])((?:~/|/)[^\\s\`"'()<>\\[\\]]+\\.(?:${EXTENSIONS}))(?=$|[\\s)"'\`\\].,;:])`,
  "gi",
);

export type PathHit = { path: string; index: number; length: number };

/** Every file path mentioned in `text`, in order, without duplicates. */
export function findPaths(text: string): PathHit[] {
  const hits: PathHit[] = [];
  const seen = new Set<string>();
  // Quoted paths first: they may contain spaces, which the bare pattern
  // cannot span. A quoted path is also skipped by the bare pattern because
  // the closing quote is not a valid terminator for it.
  for (const pattern of [QUOTED_PATTERN, BARE_PATTERN, QUOTED_DIR_PATTERN]) {
    for (const match of text.matchAll(pattern)) {
      const path = match[1];
      if (seen.has(path)) continue;
      seen.add(path);
      const index = (match.index ?? 0) + match[0].length - path.length;
      hits.push({ path, index, length: path.length });
    }
  }
  return hits.sort((a, b) => a.index - b.index);
}

/** True when the path looks like a directory rather than a file. */
export function isDirectoryPath(path: string): boolean {
  const name = path.replace(/\/$/, "").split("/").pop() ?? "";
  return !name.includes(".");
}

/** True when the path names an image the app can preview inline. */
export function isImagePath(path: string): boolean {
  return /\.(png|jpe?g|gif|webp|svg|bmp|tiff?)$/i.test(path);
}
