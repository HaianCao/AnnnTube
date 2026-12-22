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
