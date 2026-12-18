import { useId, useRef, useState } from 'react';
import type { KeyboardEvent as ReactKeyboardEvent } from 'react';
import { ArrowUp, Plus, Square } from 'lucide-react';
import { attachmentAccept, attachmentKind, visionError } from '../lib/attachments';
import type { ModelInfo } from '../lib/types';
import { useStore } from '../state/store';
import { AttachmentChips } from './AttachmentChips';
import { ComposerFooter } from './ComposerFooter';
import { RestartModelDialog } from './RestartModelDialog';
import './Composer.css';

export function Composer({ centered = false }: { centered?: boolean }) {
  const { state, actions } = useStore();
  const [text, setText] = useState('');
  const [sending, setSending] = useState(false);
  const [visionModel, setVisionModel] = useState<ModelInfo | null>(null);
  const textarea = useRef<HTMLTextAreaElement>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const visionButton = useRef<HTMLButtonElement>(null);
  const warningId = useId();
  const selected = state.models.find(model => model.id === state.selectedModelId);
  const hasRunningModel = state.models.some(model => model.status === 'on');
  const messages = state.activeChat?.messages;
  const lastAssistant = messages?.map(message => message.role).lastIndexOf('assistant') ?? -1;
  const contextTokens = messages?.[lastAssistant]?.stats?.contextTokens;
  const pending = state.pendingAttachments;
  const hasImages = pending.some(item => item.attachment?.kind === 'image')
    || messages?.some(message => message.attachments?.some(item => item.kind === 'image' && item.imagePath));
  const needsVision = !!hasImages && !selected?.vision?.active;
  const canSend = (!!text.trim() || pending.length > 0) && selected?.status === 'on'
    && !state.streaming && !sending && !needsVision && pending.every(item => item.attachment);

  async function send() {
    if (!canSend) return;
    setSending(true);
    try {
      if (await actions.sendMessage(text.trim())) {
        setText(current => current === text ? '' : current);
        if (textarea.current?.value === text) textarea.current.style.height = 'auto';
      }
    } finally {
      setSending(false);
    }
  }
  function keyDown(event: ReactKeyboardEvent<HTMLTextAreaElement>) {
    if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing) { event.preventDefault(); void send(); }
  }
  return <div className={`composer ${centered ? 'composer--centered' : ''}`}>
    <div className="composer__box">
      {!hasRunningModel && <div className="composer__hint">Enciende un modelo para empezar <button type="button" onClick={() => actions.setModelsPanelOpen(true)}>Abrir modelos</button></div>}
      <AttachmentChips items={pending} onRemove={id => {
        actions.removeAttachment(id);
        textarea.current?.focus();
      }}/>
      <textarea ref={textarea} value={text} placeholder="Escribe un mensaje…" aria-describedby={needsVision ? warningId : undefined}
        onKeyDown={keyDown} onPaste={event => {
          const clipboard = event.clipboardData;
          const files = clipboard.files.length ? Array.from(clipboard.files)
            : Array.from(clipboard.items).flatMap(item => {
              const file = item.getAsFile();
              return file ? [file] : [];
            });
          const images = files.filter(file => attachmentKind(file) === 'image' || file.type.startsWith('image/'));
          if (!images.length) return;
          event.preventDefault();
          void actions.addAttachments(images);
        }} onChange={event => { setText(event.target.value); event.target.style.height = 'auto'; event.target.style.height = event.target.scrollHeight + 'px'; }}/>
      <div className="composer__row">
        <input ref={fileInput} type="file" multiple hidden accept={attachmentAccept} onChange={event => {
          void actions.addAttachments(Array.from(event.currentTarget.files ?? []));
          event.currentTarget.value = '';
        }}/>
        <button type="button" className="composer__attach" aria-label="Adjuntar archivo" disabled={sending}
          onClick={() => fileInput.current?.click()}>
          <Plus size={16} strokeWidth={1.75}/>
        </button>
        <button type="button" className="composer__send" aria-label={state.streaming ? 'Detener generación' : 'Enviar mensaje'} disabled={!state.streaming && !canSend} onClick={() => state.streaming ? actions.stopGeneration() : void send()}>
          {state.streaming ? <Square size={16} strokeWidth={1.75}/> : <ArrowUp size={16} strokeWidth={1.75}/>}
        </button>
      </div>
    </div>
    {needsVision && <div className="composer__vision-warning">
      <span id={warningId} role="status">{visionError}</span>
      {selected?.vision?.available && !selected.vision.fromScript && <button type="button" ref={visionButton}
        disabled={selected.status === 'loading'} onClick={() => setVisionModel(selected)}>
        Activar visión (reinicia el modelo)
      </button>}
    </div>}
    {visionModel && <RestartModelDialog name={visionModel.name} description="Se reiniciará con la visión activada."
      onClose={() => {
        setVisionModel(null);
        visionButton.current?.focus();
      }} onConfirm={() => {
        setVisionModel(null);
        textarea.current?.focus();
        void actions.setModelVision(visionModel.id, true);
      }}/>}
    <ComposerFooter model={selected} hasRunningModel={hasRunningModel} contextTokens={contextTokens}/>
  </div>;
}

