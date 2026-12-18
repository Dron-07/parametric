import type { InputMessage } from './api';
import type { Attachment, AttachmentKind, Message } from './types';

const textExtensions = 'txt md mdx markdown csv tsv json jsonl xml yaml yml log html htm css scss sass less js jsx mjs cjs ts tsx mts cts py rb php java kt kts c h cpp cxx hpp cs go rs swift sql sh bash zsh fish ps1 bat cmd toml ini cfg conf lua r vue svelte graphql gql tex'.split(' ');
const imageExtensions = ['png', 'jpg', 'jpeg', 'webp', 'gif'];
const imageMimes = ['image/png', 'image/jpeg', 'image/webp', 'image/gif'];
const maxTextLength = 200_000;
export const maxAttachments = 10;
export const attachmentAccept = [...textExtensions, 'pdf', ...imageExtensions].map(ext => `.${ext}`).join(',');
export const visionError = 'Este modelo no puede ver imágenes.';

export function attachmentKind(file: File): AttachmentKind | undefined {
  const ext = file.name.split('.').pop()?.toLowerCase() ?? '';
  if (file.type === 'application/pdf' || ext === 'pdf') return 'pdf';
  if (imageMimes.includes(file.type) || imageExtensions.includes(ext)) return 'image';
  if (textExtensions.includes(ext) || /^(Dockerfile|Makefile)$/i.test(file.name)) return 'text';
}

export type PendingAttachment = {
  id: string;
  name: string;
  attachment?: Attachment;
};

type ProcessedAttachment = { attachment: Attachment; dataBase64?: string };

function encode(canvas: HTMLCanvasElement, mime: string, quality?: number): Promise<Blob> {
  return new Promise((resolve, reject) => canvas.toBlob(
    blob => blob ? resolve(blob) : reject(new Error('No se pudo codificar la imagen.')), mime, quality,
  ));
}

function base64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).split(',')[1]);
    reader.onerror = () => reject(new Error('No se pudo leer la imagen.'));
    reader.readAsDataURL(blob);
  });
}

async function encodeImage(canvas: HTMLCanvasElement, name: string, id: string): Promise<ProcessedAttachment> {
  const png = await encode(canvas, 'image/png');
  const blob = png.size > 4_000_000 ? await encode(canvas, 'image/jpeg', 0.9) : png;
  return {
    dataBase64: await base64(blob),
    attachment: {
      id, kind: 'image', name, mime: blob.type, sizeBytes: blob.size,
      width: canvas.width, height: canvas.height,
    },
  };
}

async function processImage(file: File, id: string): Promise<ProcessedAttachment> {
  const url = URL.createObjectURL(file);
  try {
    const image = new Image();
    image.src = url;
    await image.decode();
    const scale = Math.min(1, 1568 / Math.max(image.naturalWidth, image.naturalHeight));
    const canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.round(image.naturalWidth * scale));
    canvas.height = Math.max(1, Math.round(image.naturalHeight * scale));
    const context = canvas.getContext('2d');
    if (!context) throw new Error('No se pudo preparar la imagen.');
    context.drawImage(image, 0, 0, canvas.width, canvas.height);
    return await encodeImage(canvas, file.name, id);
  } finally {
    URL.revokeObjectURL(url);
  }
}

async function processPdf(file: File, attachment: Attachment, visionActive: boolean): Promise<ProcessedAttachment[]> {
  const [pdfjs, worker] = await Promise.all([
    import('pdfjs-dist'), import('pdfjs-dist/build/pdf.worker.min.mjs?url'),
  ]);
  pdfjs.GlobalWorkerOptions.workerSrc = worker.default;
  const task = pdfjs.getDocument({ data: await file.arrayBuffer() });
  try {
    const pdf = await task.promise;
    const pages: string[] = [];
    for (let number = 1; number <= pdf.numPages; number++) {
      const page = await pdf.getPage(number);
      const { items } = await page.getTextContent();
      pages.push(items.map(item => 'str' in item ? item.str + (item.hasEOL ? '\n' : ' ') : '').join('').trim());
      page.cleanup();
    }
    const scanned = pages.reduce((length, content) => length + content.length, 0) < 20 * pdf.numPages;
    if (!scanned || !visionActive) {
      return [{ attachment: {
        ...attachment, pages: pdf.numPages, scanned,
        text: pages.map((content, index) => index === 0 ? content : `\n\n--- página ${index + 1} ---\n\n${content}`).join(''),
      } }];
    }
    const images: ProcessedAttachment[] = [];
    for (let number = 1; number <= Math.min(8, pdf.numPages); number++) {
      const page = await pdf.getPage(number);
      const viewport = page.getViewport({ scale: 1200 / page.getViewport({ scale: 1 }).width });
      const canvas = document.createElement('canvas');
      canvas.width = 1200;
      canvas.height = Math.ceil(viewport.height);
      await page.render({ canvas, viewport }).promise;
      images.push(await encodeImage(canvas, `${file.name} · pág. ${number}`, number === 1 ? attachment.id : crypto.randomUUID()));
      page.cleanup();
    }
    return images;
  } finally {
    await task.destroy();
  }
}

export async function processAttachment(file: File, id: string, visionActive: boolean): Promise<ProcessedAttachment[]> {
  const kind = attachmentKind(file);
  if (!kind) throw new Error('Tipo de archivo no admitido.');
  const attachment: Attachment = {
    id, kind, name: file.name, mime: file.type || (kind === 'pdf' ? 'application/pdf' : 'text/plain'), sizeBytes: file.size,
  };
  if (kind === 'image') return [await processImage(file, id)];
  if (kind === 'pdf') return processPdf(file, attachment, visionActive);
  if (file.size > 1_000_000) throw new Error('El archivo de texto supera 1 MB.');
  const text = await file.text();
  return [{ attachment: { ...attachment, text: text.slice(0, maxTextLength), truncated: text.length > maxTextLength } }];
}

export function toInputMessage({ role, content, attachments = [] }: Message): InputMessage {
  const blocks = attachments.flatMap(item => item.kind !== 'image' && typeof item.text === 'string'
    ? [[`[Archivo: ${item.name}]`, '```', item.text, '```'].join('\n')]
    : []);
  const images = attachments.flatMap(item => item.kind === 'image' && item.imagePath ? [item.imagePath] : []);
  return { role, content: [content, ...blocks].join('\n\n'), images };
}
