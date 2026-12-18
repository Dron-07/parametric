import { Copy, Minus, Square, X } from "lucide-react";
import { useEffect, useState } from "react";
import { close, inTauri, isMaximized, minimize, onResized, toggleMaximize } from "../lib/appWindow";
import "./WindowControls.css";

const WINDOW_CONTROLS_WIDTH = 138;

export function WindowControls() {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    if (!inTauri) return;

    let active = true;
    const updateMaximized = async () => {
      const current = await isMaximized();
      if (active) setMaximized(current);
    };
    const subscription = onResized(() => { void updateMaximized(); });
    void subscription.then(() => {
      if (active) void updateMaximized();
    });

    return () => {
      active = false;
      void subscription.then(unlisten => unlisten());
    };
  }, []);

  if (!inTauri) return null;

  const MaximizeIcon = maximized ? Copy : Square;
  return (
    <div className="window-controls" role="group" aria-label="Controles de ventana" style={{ width: WINDOW_CONTROLS_WIDTH }}>
      <button type="button" aria-label="Minimizar" onClick={() => void minimize()}>
        <Minus size={16} strokeWidth={1.5} />
      </button>
      <button type="button" aria-label={maximized ? "Restaurar" : "Maximizar"} onClick={() => void toggleMaximize()}>
        <MaximizeIcon size={13} strokeWidth={1.5} />
      </button>
      <button type="button" className="window-controls__close" aria-label="Cerrar" onClick={() => void close()}>
        <X size={16} strokeWidth={1.5} />
      </button>
    </div>
  );
}
