import { useEffect, useRef, useState } from "react";
import { ChevronDown, Eye, RefreshCw, X } from "lucide-react";
import { inTauri } from "../lib/appWindow";
import { formatNumber } from "../lib/format";
import type { ModelInfo, ModelConfig } from "../lib/types";
import { useStore } from "../state/store";
import { StatusDot } from "./StatusDot";
import { Switch } from "./Switch";
import { Modal } from "./Modal";
import "./ModelsPanel.css";

function ModelCard({ model }: { model: ModelInfo }) {
  const { actions } = useStore();
  const [expanded, setExpanded] = useState(false);
  const [config, setConfig] = useState<ModelConfig>(model.config);
  const [log, setLog] = useState<string | null>(null);
  const logRef = useRef<HTMLPreElement>(null);
  useEffect(() => { setConfig(model.config); }, [model.config]);
  useEffect(() => { if (logRef.current) logRef.current.scrollTop = logRef.current.scrollHeight; }, [log]);
  const size = formatNumber(model.sizeBytes / 1e9, 1);
  const detail = model.busy ? "Generando…" : model.status === "on" ? `Activo · ${size} GB` : model.status === "off" ? `Apagado · ${size} GB` : model.status === "loading" ? "Cargando…" : `Error: ${model.error ?? ""}`;
  const launcher = model.launcher;
  const externalStopLabel = model.external ? "Apagar (cerrará el proceso externo)" : undefined;
  const showLog = () => { void actions.getModelLog(model.id).then(setLog); };
  return <article className="models-panel__card">
    <div className="models-panel__row">
      <StatusDot status={model.busy ? "busy" : model.status}/>
      <span className={model.status === "on" ? "models-panel__name" : "models-panel__name models-panel__name--off"} title={model.name}>{model.name}</span>
      <span className="models-panel__switch" title={externalStopLabel}>
        <Switch
          checked={model.status === "on" || model.status === "loading"}
          onChange={next => { void (next ? actions.startModel(model.id) : actions.stopModel(model.id)); }}
          label={externalStopLabel ?? `Encender ${model.name}`}
        />
      </span>
    </div>
    <div className="models-panel__detail">
      <div className="models-panel__status">
        <span className={model.busy ? "models-panel__busy" : `models-panel__${model.status}`}>{detail}</span>
        {model.external && <span className="models-panel__external">Abierto fuera de la app</span>}
        {model.vision?.active && <span className="models-panel__vision"><Eye size={12} aria-hidden="true"/> Visión</span>}
      </div>
      <button aria-label="Mostrar ajustes" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}><ChevronDown size={16} strokeWidth={1.75}/></button>
    </div>
    {expanded && <div className="models-panel__settings">
      {launcher ? <>
        <div>
          <div className="models-panel__launcher-label">Se arranca con tu script</div>
          <div className="models-panel__launcher-source" title={launcher.source}>
            {launcher.source.split(/[\\/]/).pop()}
          </div>
        </div>
        <pre className="models-panel__launcher-command selectable" tabIndex={0}>
          {[launcher.exe, ...launcher.args].map(arg => arg === "" || /\s/.test(arg) ? `"${arg}"` : arg).join(" ")}
        </pre>
        <div><button onClick={showLog}>Ver log</button></div>
      </> : <>
        <label>
          Contexto
          <select value={config.ctxSize} onChange={e => setConfig({ ...config, ctxSize: Number(e.target.value) })}>
            {[4096, 8192, 16384, 32768, 65536].map(n => <option key={n} value={n}>{n}</option>)}
          </select>
        </label>
        <label>
          Capas GPU
          <input type="number" placeholder="auto" value={config.gpuLayers ?? ""} onChange={e => setConfig({ ...config, gpuLayers: e.target.value === "" ? null : Number(e.target.value) })}/>
        </label>
        <label>
          Args extra
          <input className="models-panel__mono" value={config.extraArgs} onChange={e => setConfig({ ...config, extraArgs: e.target.value })}/>
        </label>
        <div><button onClick={() => void actions.updateModelConfig(model.id, {
          ...config, ctxOverride: model.config.ctxOverride ?? null, visionEnabled: model.config.visionEnabled,
        })}>Guardar</button> <button onClick={showLog}>Ver log</button></div>
        <small>Se aplica al volver a encender</small>
      </>}
    </div>}
    <Modal open={log !== null} title={`Log · ${model.name}`} onClose={() => setLog(null)}><pre ref={logRef} className="models-panel__log">{log}</pre></Modal>
  </article>;
}
export function ModelsPanel() {
  const { state, actions } = useStore();
  const [filter, setFilter] = useState("");
  const models = state.models.filter(m => m.name.toLocaleLowerCase().includes(filter.toLocaleLowerCase()));
  const panelClass = `models-panel${state.modelsPanelOpen ? " models-panel--open" : ""}${inTauri ? " models-panel--desktop" : ""}`;
  const headerClass = inTauri ? "models-panel__header models-panel__header--window-controls" : "models-panel__header";
  return <aside className={panelClass}><div className="models-panel__inner">
    <header className={headerClass} data-drag-region="">
      <div><strong>Modelos</strong><div>{state.models.filter(m => m.status === "on").length} de {state.models.length} encendidos</div></div>
      <button aria-label="Recargar lista" onClick={() => void actions.rescanModels()}><RefreshCw size={16} strokeWidth={1.75}/></button>
      <button aria-label="Cerrar panel" onClick={() => actions.setModelsPanelOpen(false)}><X size={16} strokeWidth={1.75}/></button>
    </header>
    {state.models.length > 6 && <input className="models-panel__filter" placeholder="Filtrar modelos" value={filter} onChange={e => setFilter(e.target.value)}/>}
    <div className="models-panel__list">{models.map(m => <ModelCard key={m.id} model={m}/>)}</div>
    <button className="models-panel__footer" onClick={() => actions.setView("settings")}>Carpetas y ruta de llama-server</button>
  </div></aside>;
}
