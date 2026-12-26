/** `text` as it is compared: without case and accents, so that "son tung"
 * finds "Sơn Tùng". */
export function fold(text: string): string {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase().replace(/đ/g, "d");
}

/** Tests whether a text holds every word of `query`, in any order. */
export function matcher(query: string): (text: string) => boolean {
  const words = fold(query).split(/\s+/).filter(Boolean);
  return (text) => {
    const folded = fold(text);
    return words.every((w) => folded.includes(w));
  };
}
