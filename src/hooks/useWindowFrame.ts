import { useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";

/** Whether the window is maximized and files are dragged over it; `onDrop`
 * gets the paths of files dropped on it. */
export function useWindowFrame(onDrop: (paths: string[]) => void) {
  const [maximized, setMaximized] = useState(false);
  const [draggingOver, setDraggingOver] = useState(false);
  const onDropRef = useRef(onDrop);
  onDropRef.current = onDrop;
  useEffect(() => {
    const win = getCurrentWindow();
    let disposed = false;
    void win.isMaximized().then((m) => { if (!disposed) setMaximized(m); }).catch(() => undefined);
    let unResize: (() => void) | undefined;
    let unDrop: (() => void) | undefined;
    void win.onResized(() => {
      void win.isMaximized().then((m) => { if (!disposed) setMaximized(m); }).catch(() => undefined);
    }).then((u) => {
      if (disposed) u();
      else unResize = u;
    });
    void win.onDragDropEvent((event) => {
      if (disposed) return;
      if (event.payload.type === "enter" || event.payload.type === "over") {
        setDraggingOver(true);
      } else if (event.payload.type === "leave") {
        setDraggingOver(false);
      } else if (event.payload.type === "drop") {
        setDraggingOver(false);
        if (event.payload.paths.length > 0) {
          onDropRef.current(event.payload.paths);
        }
      }
    }).then((u) => {
      if (disposed) u();
      else unDrop = u;
    });
    return () => {
      disposed = true;
      unResize?.();
      unDrop?.();
    };
  }, []);
  return { maximized, draggingOver };
}
