import { CircleCheck, CircleAlert, Info } from 'lucide-react';
import { useStore } from '../state/store';
import './Toasts.css';
export function Toasts(){const {state,actions}=useStore();return <div className="toasts" aria-live="polite">{state.toasts.map(t=><button key={t.id} className={`toasts__card toasts__card--${t.kind}`} onClick={()=>actions.dismissToast(t.id)}>{t.kind==='success'?<CircleCheck size={16} strokeWidth={1.75}/>:t.kind==='error'?<CircleAlert size={16} strokeWidth={1.75}/>:<Info size={16} strokeWidth={1.75}/>}<span>{t.text}</span></button>)}</div>}
