import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect } from "react";

export const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export async function minimize() {
  if (inTauri) await getCurrentWindow().minimize();
}

export async function toggleMaximize() {
  if (inTauri) await getCurrentWindow().toggleMaximize();
}

export async function close() {
  if (inTauri) await getCurrentWindow().close();
}

export async function isMaximized(): Promise<boolean> {
  return inTauri ? getCurrentWindow().isMaximized() : false;
}

export async function onResized(cb: () => void): Promise<() => void> {
  return inTauri ? getCurrentWindow().onResized(cb) : () => {};
}

const interactiveSelector =
  'button, a, input, textarea, select, [role="button"], [role="switch"], [contenteditable="true"], [data-no-drag]';

export function useWindowDrag() {
  useEffect(() => {
    if (!inTauri) return;

    const handleMouseDown = (event: MouseEvent) => {
      if (event.button !== 0 || !(event.target instanceof Element)) return;
      if (!event.target.closest("[data-drag-region]") || event.target.closest(interactiveSelector)) return;

      if (event.detail === 2) {
        void toggleMaximize();
      } else {
        void getCurrentWindow().startDragging();
      }
    };

    document.addEventListener("mousedown", handleMouseDown);
    return () => document.removeEventListener("mousedown", handleMouseDown);
  }, []);
}
