/** Path helpers shared by the library UI (Windows paths are case-insensitive). */

// Windows takes both slashes and any case; elsewhere both make another folder.
const isWindowsPath = (p: string) => /^([a-z]:|\\\\)/i.test(p.trim());

const normDir = (p: string, windows: boolean) => {
  const dir = p.trim();
  return (windows ? dir.replace(/\\/g, "/").toLowerCase() : dir).replace(/\/+$/, "");
};

/** True when `dir` is the library folder or one of its subfolders. */
export function isInsideLibrary(dir: string, root: string): boolean {
  if (!root.trim()) return true;
  const windows = isWindowsPath(root);
  const d = normDir(dir, windows);
  const r = normDir(root, windows);
  return d === r || d.startsWith(`${r}/`);
}

/** Whether `s` is a web address rather than a file's path or a search. */
export const isWebLink = (s: string): boolean => /^https?:\/\//i.test(s.trim());

/** File types with sound alone, as the core knows them. */
export const AUDIO_EXTS = ["mp3", "m4a", "opus", "ogg", "flac", "wav"];

/** Whether a library file is a copy the app compressed. */
export const isCompressed = (path: string): boolean => path.toLowerCase().endsWith(".annntube.mp4");
