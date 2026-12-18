import { useEffect, useRef, useState } from 'react';
import { AlertCircle, ArrowDown, Brain, ChevronDown, Copy, RotateCcw } from 'lucide-react';
import { formatNumber } from '../lib/format';
import { shortModelName } from '../lib/modelName';
import type { Attachment, Message } from '../lib/types';
import { useStore } from '../state/store';
import { AttachmentChips } from './AttachmentChips';
import { Composer } from './Composer';
import { DropOverlay } from './DropOverlay';
import { EmptyChat } from './EmptyChat';
import { ImageViewer } from './ImageViewer';
import { Markdown } from './Markdown';
import './ChatView.css';

function AssistantMessage({ message, streaming, last, regenerate }: { message: Message; streaming: boolean; last: boolean; regenerate: () => void }) {
  const [expanded, setExpanded] = useState(streaming && !message.content);
  return <div className="chat-view__assistant">{message.reasoning && <div className="chat-view__thinking"><button type="button" onClick={() => setExpanded(!expanded)} aria-expanded={expanded}><Brain size={16} strokeWidth={1.75}/> Pensamiento <ChevronDown size={16} strokeWidth={1.75}/></button>{expanded && <div className="chat-view__reasoning">{message.reasoning}</div>}</div>}<Markdown text={message.content}/>{streaming && <span className="chat-view__caret"/>}{message.error && <div className="chat-view__error"><AlertCircle size={16} strokeWidth={1.75}/>{message.error}</div>}{!streaming && <div className="chat-view__meta">{message.modelName && <span title={message.modelName}>{shortModelName(message.modelName)}</span>}{message.stats && <span>{formatNumber(message.stats.tokensPerSecond, 1)} tok/s</span>}<button type="button" onClick={() => void navigator.clipboard.writeText(message.content)}><Copy size={16} strokeWidth={1.75}/> Copiar</button>{last && <button type="button" onClick={regenerate}><RotateCcw size={16} strokeWidth={1.75}/> Regenerar</button>}</div>}</div>;
}
export function ChatView() {
  const { state, actions } = useStore();
  const scroll = useRef<HTMLDivElement>(null);
  const nearBottom = useRef(true);
  const [showDown, setShowDown] = useState(false);
  const [image, setImage] = useState<{ attachment: Attachment; opener: HTMLButtonElement; chatId: string } | null>(null);
  const chat = state.activeChat;
  const streaming = !!chat && state.streaming?.chatId === chat.id;
  useEffect(() => { nearBottom.current = true; setShowDown(false); }, [chat?.id]);
  useEffect(() => { if (nearBottom.current && scroll.current) scroll.current.scrollTop = scroll.current.scrollHeight; }, [chat?.messages, streaming]);
  const lastAssistant = chat?.messages.map(message => message.role).lastIndexOf('assistant') ?? -1;
  return <DropOverlay onFiles={files => void actions.addAttachments(files)}>
    {!chat || chat.messages.length === 0 ? <EmptyChat/> : <div className="chat-view">
      <div className="chat-view__scroll" ref={scroll} onScroll={event => {
        const el = event.currentTarget;
        nearBottom.current = el.scrollHeight - el.scrollTop - el.clientHeight <= 80;
        setShowDown(!nearBottom.current);
      }}>
        <div className="chat-view__column">
          {chat.messages.map((message, index) => message.role === 'user'
            ? <div key={message.id} className="chat-view__user selectable">
              {message.content}
              <AttachmentChips items={(message.attachments ?? []).map(attachment => ({
                id: attachment.id, name: attachment.name, attachment,
              }))} onPreview={(attachment, opener) => setImage({ attachment, opener, chatId: chat.id })}/>
            </div>
            : <AssistantMessage key={message.id} message={message} streaming={streaming && index === lastAssistant}
              last={index === lastAssistant} regenerate={() => void actions.regenerate()}/>)}
        </div>
      </div>
      {showDown && <button className="chat-view__down" type="button" aria-label="Ir al final" onClick={() => {
        scroll.current?.scrollTo({ top: scroll.current.scrollHeight, behavior: 'smooth' });
      }}><ArrowDown size={16} strokeWidth={1.75}/></button>}
      <div className="chat-view__dock"><Composer/></div>
    </div>}
    {image && image.chatId === chat?.id && <ImageViewer attachment={image.attachment} opener={image.opener} onClose={() => setImage(null)}/>}
  </DropOverlay>;
}

