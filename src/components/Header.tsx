import { useState } from 'react';
import { PanelLeftOpen, PanelRight, Pin } from 'lucide-react';
import { inTauri } from '../lib/appWindow';
import { useStore } from '../state/store';
import { StatusDot } from './StatusDot';
import './Header.css';
export function Header(){
  const {state,actions}=useStore();
  const [editing,setEditing]=useState(false);
  const [title,setTitle]=useState('');
  const chat=state.activeChat;
  const headerClass = inTauri && !state.modelsPanelOpen ? 'header header--window-controls' : 'header';

  return <header className={headerClass} data-drag-region="">
    {!state.sidebarOpen&&<button aria-label="Abrir barra lateral" onClick={actions.toggleSidebar}><PanelLeftOpen size={16} strokeWidth={1.75}/></button>}
    {editing&&chat?<input autoFocus value={title} onChange={e=>setTitle(e.target.value)} onBlur={()=>setEditing(false)} onKeyDown={e=>{if(e.key==='Enter'){if(title.trim())void actions.renameChat(chat.id,title.trim());setEditing(false)}if(e.key==='Escape')setEditing(false)}}/>:<button className="header__title" onClick={()=>{if(chat){setTitle(chat.title);setEditing(true)}}}>{chat?.title??'Nuevo chat'}</button>}
    <div className="header__spacer" data-drag-region=""/>
    {chat&&<button className={chat.pinned?'header__pinned':''} aria-label={chat.pinned?'Desfijar chat':'Fijar chat'} onClick={()=>void actions.togglePin(chat.id)}><Pin size={16} strokeWidth={1.75}/></button>}
    <button className="header__models" onClick={()=>actions.setModelsPanelOpen(!state.modelsPanelOpen)}><StatusDot status="on"/>Modelos <span>{state.models.filter(m=>m.status==='on').length}</span><PanelRight size={16} strokeWidth={1.75}/></button>
  </header>
}
