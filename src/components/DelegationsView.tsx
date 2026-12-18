import { useEffect, useState } from "react";
import { GitFork } from "lucide-react";
import { isDelegationPending } from "../lib/delegations";
import { formatNumber } from "../lib/format";
import { shortModelName } from "../lib/modelName";
import type { DelegationFilter } from "../state/store";
import { useStore } from "../state/store";
import { StatusDot } from "./StatusDot";
import { Markdown } from "./Markdown";
import "./DelegationsView.css";
const filters: [DelegationFilter, string][] = [["all","Todas"],["running","En curso"],["done","Completadas"],["failed","Fallidas"]];
const labels = { queued:"En cola", running:"Ejecutando", done:"Completada", failed:"Fallida" };
function duration(ms: number) { const seconds = Math.max(0, ms / 1000); return seconds >= 60 ? `${Math.floor(seconds / 60)} min ${Math.floor(seconds % 60)} s` : `${formatNumber(seconds, 1)} s`; }
function relative(ms: number) { const mins = Math.floor(Math.max(0, ms) / 60000); return mins < 1 ? "ahora" : mins < 60 ? `hace ${mins} min` : mins < 1440 ? `hace ${Math.floor(mins / 60)} h` : mins < 2880 ? "ayer" : `hace ${Math.floor(mins / 1440)} días`; }
export function DelegationsView() {
 const { state, actions } = useStore(); const [expanded, setExpanded] = useState<string | null>(null); const [now, setNow] = useState(Date.now());
 useEffect(() => { const timer = window.setInterval(() => setNow(Date.now()), 1000); return () => window.clearInterval(timer); }, []);
 const items = state.delegations.filter(d => state.delegationFilter === "all" || (state.delegationFilter === "running" ? isDelegationPending(d) : d.status === state.delegationFilter));
 const copy = (text: string) => { void navigator.clipboard.writeText(text).then(() => actions.toast("success", "Copiado")); };
 return <div className="delegations-view"><h1>Delegadas</h1><p className="delegations-view__subtitle">Tareas que Claude encarga a tus modelos locales</p><div className="delegations-view__filters">{filters.map(([id,label]) => <button key={id} className={state.delegationFilter === id ? "delegations-view__active" : ""} onClick={() => actions.setDelegationFilter(id)}>{label}</button>)}</div>{state.delegations.length === 0 ? <div className="delegations-view__empty"><GitFork size={24} strokeWidth={1.75}/><h2>Aún no hay delegadas</h2><p>Conecta Claude con este comando y pídele que delegue tareas a tus modelos:</p><div className="delegations-view__code"><code>{state.apiInfo?.mcpCommand}</code><button onClick={() => copy(state.apiInfo?.mcpCommand ?? "")}>Copiar</button></div></div> : <div className="delegations-view__list">{items.map(d => <div key={d.id}><button className="delegations-view__row" onClick={() => setExpanded(expanded === d.id ? null : d.id)} aria-expanded={expanded === d.id}><span><StatusDot status={d.status}/> {labels[d.status]}</span><span className="delegations-view__title">{d.title}</span><span className="delegations-view__model" title={d.modelName}>{shortModelName(d.modelName)}</span><span>{d.startedAt ? duration((d.finishedAt ?? now) - d.startedAt) : "—"}</span><span>{relative(now - d.createdAt)}</span></button>{expanded === d.id && <div className="delegations-view__expanded"><strong>Prompt</strong><p>{d.prompt}</p><strong>Resultado</strong>{d.error ? <p className="delegations-view__error">{d.error}</p> : d.output ? <><button onClick={() => copy(d.output ?? "")}>Copiar</button><Markdown text={d.output}/></> : <p>Sin resultado todavía</p>}</div>}</div>)}</div>}</div>;
}
