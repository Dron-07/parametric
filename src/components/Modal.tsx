import { useEffect } from 'react';
import type { ReactNode } from 'react';
import { X } from 'lucide-react';
import './Modal.css';
export function Modal({open,title,onClose,children,width}:{open:boolean;title:string;onClose():void;children:ReactNode;width?:number}){useEffect(()=>{if(!open)return;const key=(e:KeyboardEvent)=>{if(e.key==='Escape')onClose()};document.addEventListener('keydown',key);return()=>document.removeEventListener('keydown',key)},[open,onClose]);if(!open)return null;return <div className="modal" onMouseDown={e=>{if(e.target===e.currentTarget)onClose()}}><div className="modal__panel" role="dialog" aria-modal="true" aria-label={title} style={{width}}><header className="modal__header"><span>{title}</span><button aria-label="Cerrar" onClick={onClose}><X size={16} strokeWidth={1.75}/></button></header><div className="modal__body">{children}</div></div></div>}
