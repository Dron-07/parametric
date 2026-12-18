import { useEffect } from "react";
import { PanelLeftOpen } from "lucide-react";
import { useStore } from "./state/store";
import { Sidebar } from "./components/Sidebar";
import { Header } from "./components/Header";
import { ChatView } from "./components/ChatView";
import { ModelsPanel } from "./components/ModelsPanel";
import { DelegationsView } from "./components/DelegationsView";
import { SettingsView } from "./components/SettingsView";
import { SearchModal } from "./components/SearchModal";
import { Toasts } from "./components/Toasts";
import { WindowControls } from "./components/WindowControls";
import { inTauri, useWindowDrag } from "./lib/appWindow";

export default function App() {
 const {state, actions} = useStore();
 useWindowDrag();
 const topbarClass = inTauri && !state.modelsPanelOpen ? "app__topbar app__topbar--window-controls" : "app__topbar";
 useEffect(() => { const handle = (event: KeyboardEvent) => { if (event.ctrlKey && !event.altKey && !event.metaKey) { const key = event.key.toLowerCase(); if (key === "n") { event.preventDefault(); actions.newChat(); actions.setView("chat"); } else if (key === "k") { event.preventDefault(); actions.setSearchOpen(true); } else if (key === "b") { event.preventDefault(); actions.toggleSidebar(); } else if (key === "m") { event.preventDefault(); actions.setModelsPanelOpen(!state.modelsPanelOpen); } } else if (event.key === "Escape") { const target = document.activeElement; if (target instanceof HTMLElement && (target.isContentEditable || ["INPUT","TEXTAREA","SELECT"].includes(target.tagName))) return; event.preventDefault(); actions.setSearchOpen(false); actions.setModelsPanelOpen(false); } }; window.addEventListener("keydown", handle); return () => window.removeEventListener("keydown", handle); }, [actions, state.modelsPanelOpen]);
 return (
  <div className="app">
   <Sidebar/>
   <main className="app__main">
    {state.view === "chat" ? <><Header/><ChatView/></> : <>
     {(state.view === "settings" || inTauri) && (
      <div className={topbarClass} data-drag-region="">
       {!state.sidebarOpen && <button aria-label="Abrir barra lateral" onClick={actions.toggleSidebar}><PanelLeftOpen size={16} strokeWidth={1.75}/></button>}
       <button onClick={() => actions.setView("chat")}>Volver al chat</button>
      </div>
     )}
     {state.view === "delegations" ? <DelegationsView/> : <SettingsView/>}
    </>}
   </main>
   <ModelsPanel/>
   <SearchModal/>
   <Toasts/>
   <WindowControls/>
  </div>
 );
}
