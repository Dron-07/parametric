import type { KeyboardEvent } from 'react';
import { createPortal } from 'react-dom';
import { shortModelName } from '../lib/modelName';
import { Modal } from './Modal';

export function trapDialogTab(event: KeyboardEvent<HTMLDivElement>) {
  if (event.key !== 'Tab') return;
  const fields = event.currentTarget.querySelectorAll<HTMLElement>('button, textarea, input');
  const first = fields[0];
  const last = fields[fields.length - 1];
  if (event.shiftKey && document.activeElement === first) {
    event.preventDefault();
    last.focus();
  } else if (!event.shiftKey && document.activeElement === last) {
    event.preventDefault();
    first.focus();
  }
}

export function RestartModelDialog({ name, description, onClose, onConfirm }: {
  name: string;
  description: string;
  onClose(): void;
  onConfirm(): void;
}) {
  return createPortal(
    <div onKeyDown={trapDialogTab}>
      <Modal open width={400} title={`¿Reiniciar ${shortModelName(name)}?`} onClose={onClose}>
        <div className="chat-settings">
          <p className="model-menu__restart-description">{description} Las respuestas en curso se cortarán.</p>
          <footer className="chat-settings__footer">
            <button type="button" autoFocus onClick={onClose}>Cancelar</button>
            <button type="button" className="chat-settings__save" onClick={onConfirm}>Reiniciar</button>
          </footer>
        </div>
      </Modal>
    </div>,
    document.body,
  );
}
