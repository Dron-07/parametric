import { useEffect, useState } from 'react';
import { FileCode, FileImage, FileText, Loader2, X, ZoomIn } from 'lucide-react';
import { api } from '../lib/api';
import type { PendingAttachment } from '../lib/attachments';
import { formatNumber } from '../lib/format';
import type { Attachment } from '../lib/types';
import './AttachmentChips.css';

export function useAttachmentImage(path?: string) {
  const [result, setResult] = useState<{ path: string; url: string | null }>();
  useEffect(() => {
    if (!path) return;
    let active = true;
    void api.readAttachment(path).then(
      url => { if (active) setResult({ path, url }); },
      () => { if (active) setResult({ path, url: null }); },
    );
    return () => { active = false; };
  }, [path]);
  return result?.path === path ? result?.url : undefined;
}

function attachmentSize(attachment: Attachment) {
  if (attachment.pages != null) return `${formatNumber(attachment.pages)} pág.`;
  const bytes = attachment.sizeBytes;
  if (bytes < 1000) return `${formatNumber(bytes)} B`;
  if (bytes < 1_000_000) return `${formatNumber(bytes / 1000, 1)} kB`;
  return `${formatNumber(bytes / 1_000_000, 1)} MB`;
}

function AttachmentChip({ item, onRemove, onPreview }: {
  item: PendingAttachment;
  onRemove?(id: string): void;
  onPreview?(attachment: Attachment, opener: HTMLButtonElement): void;
}) {
  const { attachment, id, name } = item;
  const url = useAttachmentImage(attachment?.imagePath);
  const warning = attachment?.scanned ? 'PDF escaneado: sin texto que leer' : undefined;
  const isImage = attachment?.kind === 'image';
  const Icon = isImage ? FileImage
    : attachment?.kind === 'text' && !/\.(txt|md|markdown|log)$/i.test(name) ? FileCode : FileText;
  if (attachment?.kind === 'image' && attachment.imagePath && onPreview) {
    return <button type="button" className="attachment-chips__preview" aria-label={`Ampliar ${name}`}
      title={name} onClick={event => onPreview(attachment, event.currentTarget)}>
      {url ? <img src={url} alt=""/> : <Icon size={24} aria-hidden="true"/>}
      <ZoomIn className="attachment-chips__zoom" size={14} aria-hidden="true"/>
    </button>;
  }
  return <div className={`attachment-chips__chip${warning ? ' attachment-chips__chip--scanned' : ''}`}
    title={[name, warning, attachment?.truncated ? 'Texto truncado' : undefined].filter(Boolean).join(' · ')}>
    {!attachment ? <Loader2 className="attachment-chips__spinner" size={16} aria-hidden="true"/>
      : url ? <img src={url} alt=""/> : <Icon size={16} aria-hidden="true"/>}
    <span className="attachment-chips__name">{name}</span>
    <span className="attachment-chips__detail">{attachment ? attachmentSize(attachment) : 'Procesando…'}</span>
    {warning && <span className="attachment-chips__detail">{warning}</span>}
    {onRemove && <button type="button" className="attachment-chips__remove" aria-label={`Quitar ${name}`}
      onClick={() => onRemove(id)}><X size={14} aria-hidden="true"/></button>}
  </div>;
}

export function AttachmentChips({ items, onRemove, onPreview }: {
  items: PendingAttachment[];
  onRemove?(id: string): void;
  onPreview?(attachment: Attachment, opener: HTMLButtonElement): void;
}) {
  if (!items.length) return null;
  return <div className={`attachment-chips${onRemove ? ' attachment-chips--composer' : ''}`} aria-label="Adjuntos" role="group">
    {items.map(item => <AttachmentChip key={item.id} item={item} onRemove={onRemove} onPreview={onPreview}/>)}
  </div>;
}
