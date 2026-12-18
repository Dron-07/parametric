import { useRef, useState } from 'react';
import type { DragEvent, ReactNode } from 'react';
import { Paperclip } from 'lucide-react';
import './DropOverlay.css';

export function DropOverlay({ children, onFiles }: { children: ReactNode; onFiles(files: File[]): void }) {
  const depth = useRef(0);
  const [active, setActive] = useState(false);
  const hasFiles = (event: DragEvent) => event.dataTransfer.types.includes('Files');
  return <div className="drop-area" onDragEnter={event => {
    if (!hasFiles(event)) return;
    event.preventDefault();
    depth.current += 1;
    setActive(true);
  }} onDragOver={event => {
    if (!hasFiles(event)) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = 'copy';
  }} onDragLeave={() => {
    depth.current = Math.max(0, depth.current - 1);
    if (!depth.current) setActive(false);
  }} onDrop={event => {
    depth.current = 0;
    setActive(false);
    if (!hasFiles(event)) return;
    event.preventDefault();
    onFiles(Array.from(event.dataTransfer.files));
  }}>
    {children}
    {active && <div className="drop-overlay" role="status">
      <Paperclip size={20} aria-hidden="true"/> Suelta para adjuntar
    </div>}
  </div>;
}
