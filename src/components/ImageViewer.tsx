import { useLayoutEffect, useRef } from 'react';
import { createPortal } from 'react-dom';
import type { Attachment } from '../lib/types';
import { useAttachmentImage } from './AttachmentChips';
import { Modal } from './Modal';
import { trapDialogTab } from './RestartModelDialog';

export function ImageViewer({ attachment, opener, onClose }: {
  attachment: Attachment;
  opener: HTMLButtonElement;
  onClose(): void;
}) {
  const scope = useRef<HTMLDivElement>(null);
  const url = useAttachmentImage(attachment.imagePath);
  useLayoutEffect(() => {
    scope.current?.querySelector('button')?.focus();
    return () => { if (opener.isConnected) opener.focus(); };
  }, [opener]);
  return createPortal(
    <div ref={scope} onKeyDown={trapDialogTab}>
      <Modal open title={attachment.name} onClose={onClose} width={760}>
        {url ? <img className="image-viewer__image" src={url} alt={attachment.name}/>
          : <p role="status">{url === null ? 'No se pudo abrir la imagen.' : 'Cargando imagen…'}</p>}
      </Modal>
    </div>,
    document.body,
  );
}
