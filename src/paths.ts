/** Path helpers shared by the library UI (Windows paths are case-insensitive). */

const normDir = (p: string) => p.trim().replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();

/** True when `dir` is the library folder or one of its subfolders. */
export function isInsideLibrary(dir: string, root: string): boolean {
  if (!root.trim()) return true;
  const d = normDir(dir);
  const r = normDir(root);
  return d === r || d.startsWith(`${r}\\`);
}
