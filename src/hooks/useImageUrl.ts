import { useEffect, useState } from "react";
import { thumbUrl } from "../api";
import { isWebLink } from "../paths";

/** The address of a video's picture: a link as it is, or that of a file the
 * app made. "" while there is none. */
export function useImageUrl(picture: string | null | undefined): string {
  const online = !!picture && isWebLink(picture);
  const [local, setLocal] = useState("");
  useEffect(() => {
    let alive = true;
    setLocal("");
    if (picture && !online) {
      void thumbUrl(picture)
        .then((u) => {
          if (alive) setLocal(u);
        })
        .catch(() => undefined);
    }
    return () => {
      alive = false;
    };
  }, [picture, online]);
  return online ? picture : local;
}
