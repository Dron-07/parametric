export type ModelStatus = 'off' | 'loading' | 'on' | 'error';
export interface ModelConfig { ctxSize: number; ctxOverride: number | null; gpuLayers: number | null; extraArgs: string; visionEnabled: boolean }
export interface VisionInfo { available: boolean; mmprojPath: string | null; fromScript: boolean; active: boolean }
interface Launcher { source: string; exe: string; args: string[]; port: number | null }
interface ReasoningInfo { toggle: boolean; levels: string[]; default: string | null }
export interface ModelInfo {
  id: string; name: string; path: string; sizeBytes: number; parts: number; folder: string;
  status: ModelStatus; busy: boolean; port: number | null; error: string | null; config: ModelConfig;
  launcher: Launcher | null; external: boolean; reasoning: ReasoningInfo | null;
  ctxSize: number | null;
  maxCtx: number | null;
  scriptCtx: number | null;
  kvBytesPerToken: number | null;
  vision: VisionInfo;
}
export interface Settings { llamaServerPath: string; modelDirs: string[]; basePort: number; apiPort: number }
export interface MessageStats { tokens: number; tokensPerSecond: number; ms: number; contextTokens?: number }
export interface Message {
  id: string; role: 'user' | 'assistant'; content: string; reasoning?: string; modelId?: string;
  modelName?: string; createdAt: number; stats?: MessageStats; error?: string;
  attachments?: Attachment[];
}
export type AttachmentKind = 'text' | 'pdf' | 'image';
export interface Attachment {
  id: string;
  kind: AttachmentKind;
  name: string;
  mime: string;
  sizeBytes: number;
  text?: string;
  pages?: number;
  scanned?: boolean;
  imagePath?: string;
  width?: number;
  height?: number;
  truncated?: boolean;
}
export interface ChatMeta { id: string; title: string; pinned: boolean; createdAt: number; updatedAt: number; modelId: string | null }
export interface ChatOptions { effort: string | null; temperature: number | null; maxTokens: number | null }
export interface Chat extends ChatMeta, ChatOptions { systemPrompt: string; messages: Message[] }
export type DelegationStatus = 'queued' | 'running' | 'done' | 'failed';
export interface Delegation {
  id: string; title: string; prompt: string; system: string | null; modelId: string; modelName: string;
  status: DelegationStatus; source: 'claude' | 'app'; createdAt: number; startedAt: number | null;
  finishedAt: number | null; output: string | null; error: string | null; tokens: number | null; tokensPerSecond: number | null;
  contextTokens?: number;
}
export interface ApiInfo { port: number; token: string; mcpCommand: string }
