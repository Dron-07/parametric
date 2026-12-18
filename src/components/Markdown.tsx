import { isValidElement, useState } from 'react';
import type { ReactNode } from 'react';
import ReactMarkdown from 'react-markdown';
import remarkGfm from 'remark-gfm';
import rehypeHighlight from 'rehype-highlight';
import { Copy, Check } from 'lucide-react';
import './Markdown.css';

function CodeBlock({ children }: { children?: ReactNode }) {
  const [copied, setCopied] = useState(false);
  const props = isValidElement<{ className?: string; children?: ReactNode }>(children) ? children.props : undefined;
  const language = props?.className?.match(/language-([^\s]+)/)?.[1] ?? 'texto';
  const content = String(props?.children ?? '').replace(/\n$/, '');
  async function copy() {
    await navigator.clipboard.writeText(content);
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1500);
  }
  return <div className="markdown__code"><div className="markdown__code-header"><span>{language}</span><button type="button" onClick={() => void copy()}>{copied ? <Check size={16} strokeWidth={1.75}/> : <Copy size={16} strokeWidth={1.75}/>} Copiar</button></div><pre>{children}</pre></div>;
}
export function Markdown({ text }: { text: string }) {
  return <div className="markdown selectable"><ReactMarkdown remarkPlugins={[remarkGfm]} rehypePlugins={[rehypeHighlight]} components={{ pre: ({ children }) => <CodeBlock>{children}</CodeBlock> }}>{text}</ReactMarkdown></div>;
}

