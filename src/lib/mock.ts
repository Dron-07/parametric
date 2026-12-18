import { effectiveModelContext } from './modelContext';
import type { ApiInfo, Chat, ChatMeta, Delegation, ModelConfig, ModelInfo, Settings } from './types';
import type { Delta, Done, SendRequest } from './api';

type Events = { models: ModelInfo[]; delta: Delta; done: Done; delegation: Delegation };
const listeners: { [K in keyof Events]: Set<(v: Events[K]) => void> } = { models: new Set(), delta: new Set(), done: new Set(), delegation: new Set() };
function emit<K extends keyof Events>(key: K, value: Events[K]) { listeners[key].forEach(fn => fn(value)); }
function subscribe<K extends keyof Events>(key: K, fn: (v: Events[K]) => void): Promise<() => void> { listeners[key].add(fn); return Promise.resolve(() => { listeners[key].delete(fn); }); }
export const mockOn = { modelsChanged: (fn: (v: ModelInfo[]) => void) => subscribe('models', fn), chatDelta: (fn: (v: Delta) => void) => subscribe('delta', fn), chatDone: (fn: (v: Done) => void) => subscribe('done', fn), delegationsChanged: (fn: (v: Delegation) => void) => subscribe('delegation', fn) };
const folder = 'C:\\Users\\usuario\\models';
const miniFolder = 'C:\\Users\\usuario\\modelos';
const baseFolder = `${folder}\\Modelo-35B`;
const plusFolder = `${folder}\\Modelo-35B-Plus`;
const miniPath = `${miniFolder}\\Mini-3B-Q4_K_M.gguf`;
const basePath = `${baseFolder}\\Modelo-35B-UD-Q4_K_M-00001-of-00002.gguf`;
const plusPath = `${plusFolder}\\Modelo-35B-Plus-IQ4_XS.gguf`;
const baseExe = 'C:\\Users\\usuario\\AppData\\Local\\llama.cpp\\b13059\\llama-server.exe';
const noVision = { available: false, mmprojPath: null, fromScript: false, active: false };
const mockVision = (modelFolder: string) => ({
  ...noVision, available: true, mmprojPath: `${modelFolder}\\mmproj-Modelo-F16.gguf`,
});
const models: ModelInfo[] = [
  {
    id: 'model-1', name: 'Mini-3B-Q4_K_M', path: miniPath,
    sizeBytes: 2.1e9, parts: 1, folder: miniFolder,
    status: 'on', busy: false, port: 8080, error: null, external: true, ctxSize: 16384,
    maxCtx: 262144, scriptCtx: 16384, kvBytesPerToken: 36864,
    reasoning: { toggle: true, levels: [], default: 'on' },
    vision: noVision,
    config: { ctxSize: 8192, ctxOverride: null, gpuLayers: null, extraArgs: '', visionEnabled: false },
    launcher: {
      source: `${miniFolder}\\Mini-chat.cmd`,
      exe: `${miniFolder}\\llama-cuda\\llama-server.exe`,
      args: ['-m', miniPath, '-ngl', '99', '-fa', 'on', '-c', '16384',
        '-ctk', 'q8_0', '-ctv', 'q8_0', '-np', '1', '--jinja', '--port', '8080'],
      port: 8080,
    },
  },
  {
    id: 'model-0', name: 'Modelo-35B-UD-Q4_K_M', path: basePath,
    sizeBytes: 35.2e9, parts: 2, folder: baseFolder,
    status: 'off', busy: false, port: null, error: null, external: false, ctxSize: null,
    maxCtx: 131072, scriptCtx: 32768, kvBytesPerToken: 20480,
    reasoning: { toggle: true, levels: ['low', 'high', 'xhigh'], default: 'high' },
    vision: mockVision(baseFolder),
    config: { ctxSize: 8192, ctxOverride: null, gpuLayers: null, extraArgs: '', visionEnabled: false },
    launcher: {
      source: `${baseFolder}\\Iniciar Modelo.cmd`,
      exe: baseExe,
      args: ['-m', basePath, '--load-mode', 'mmap', '--lazy-mode', 'on', '-t', '6',
        '-c', '32768', '-np', '1', '--cache-ram', '1024', '--alias', 'modelo-35b',
        '--host', '127.0.0.1', '--port', '8080', '--temp', '1.0', '--top-p', '0.95',
        '--top-k', '20', '--min-p', '0.0'],
      port: 8080,
    },
  },
  {
    id: 'model-2', name: 'Modelo-35B-Plus-IQ4_XS', path: plusPath,
    sizeBytes: 33.6e9, parts: 1, folder: plusFolder,
    status: 'off', busy: false, port: null, error: null, external: false, ctxSize: null,
    maxCtx: 131072, scriptCtx: 32768, kvBytesPerToken: 20480,
    reasoning: { toggle: true, levels: ['low', 'high', 'xhigh'], default: 'high' },
    vision: mockVision(plusFolder),
    config: { ctxSize: 8192, ctxOverride: null, gpuLayers: null, extraArgs: '', visionEnabled: false },
    launcher: {
      source: `${plusFolder}\\Iniciar Modelo Plus.cmd`,
      exe: baseExe,
      args: ['-m', plusPath, '--lora-scaled', `${plusFolder}\\Modelo-35B-Plus-V2-DenseOnly.gguf:1.5`,
        '--lazy-mode', 'auto', '-ngl', '99', '--cpu-moe', '--fit', 'off',
        '-ot', 'token_embd\\.weight=CPU', '-t', '6', '-c', '32768', '-np', '1',
        '-ctk', 'q8_0', '-ctv', 'q8_0', '--flash-attn', 'on',
        '--alias', 'modelo-35b', '--host', '127.0.0.1', '--port', '8080',
        '--temp', '0.7', '--top-p', '0.85', '--top-k', '20', '--min-p', '0.05'],
      port: 8080,
    },
  },
];
let settings: Settings = { llamaServerPath: 'C:\\llama\\llama-server.exe', modelDirs: [folder, miniFolder], basePort: 8081, apiPort: 47821 };
let info: ApiInfo = { port: 47821, token: 'mock-token-0123456789abcdef', mcpCommand: 'claude mcp add myai -- node "C:\\localai\\mcp-server\\dist\\index.js"' };
const now = Date.now();
let chats: Chat[] = [0, 0, 1, 3, 12, 40].map((days, i) => ({ id: `chat-${i}`, title: ['Ejemplo de código', 'Ideas para un proyecto', 'Resumen de notas', 'Plan semanal', 'Preguntas técnicas', 'Conversación anterior'][i], pinned: i < 2, createdAt: now - days * 86400000 - i * 1000, updatedAt: now - days * 86400000 - i * 1000, modelId: models[0].id, systemPrompt: '', effort: null, temperature: null, maxTokens: null, messages: i === 0 ? [{ id: 'm1', role: 'user', content: 'Hola', createdAt: now - 4000 }, { id: 'm2', role: 'assistant', content: '¡Hola! ¿En qué puedo ayudarte?', createdAt: now - 3000, stats: { tokens: 10, tokensPerSecond: 41.7, ms: 240, contextTokens: 11420 } }, { id: 'm3', role: 'user', content: 'Muéstrame un ejemplo', createdAt: now - 2000 }, { id: 'm4', role: 'assistant', content: 'Aquí tienes:\n\n```ts\nconst saludo = "Hola";\n```', createdAt: now - 1000, modelId: models[0].id, modelName: models[0].name, stats: { tokens: 24, tokensPerSecond: 41.7, ms: 576, contextTokens: 11468 } }] : [] }));
const delegations: Delegation[] = (['running', 'queued', 'done', 'done', 'failed'] as const).map((status, i) => ({ id: `delegation-${i}`, title: `Tarea delegada ${i + 1}`, prompt: 'Analiza y resume el contenido.', system: null, modelId: models[0].id, modelName: models[0].name, status, source: 'claude', createdAt: now - i * 60000, startedAt: status === 'queued' ? null : now - i * 60000, finishedAt: status === 'done' || status === 'failed' ? now - i * 60000 + 10000 : null, output: status === 'done' ? '## Resultado\n\n- Análisis completado\n- Resumen preparado' : null, error: status === 'failed' ? 'Error de generación' : null, tokens: status === 'done' ? 100 : null, tokensPerSecond: status === 'done' ? 41.7 : null, ...(status === 'done' ? { contextTokens: 132 } : {}) }));
function chatMeta({ id, title, pinned, createdAt, updatedAt, modelId }: Chat): ChatMeta {
 return { id, title, pinned, createdAt, updatedAt, modelId };
}

const timers = new Map<string, ReturnType<typeof setInterval>>();
const model = (id: string) => { const m = models.find(x => x.id === id); if (!m) throw new Error('Modelo no encontrado'); return m; };
const changed = () => emit('models', models.map(m => ({ ...m })));
const loadTimers = new Map<string, ReturnType<typeof setTimeout>>();
const attachmentData = new Map<string, string>();
const attachmentFolder = (id: string) => `C:\\myai\\chats\\${id}\\attachments\\`;

function clearLoadTimer(id: string) {
 const timer = loadTimers.get(id);
 if (timer !== undefined) clearTimeout(timer);
 loadTimers.delete(id);
}

function startModel(m: ModelInfo) {
 clearLoadTimer(m.id);
 const ctxSize = effectiveModelContext(m);
 m.status = 'loading';
 m.vision = { ...m.vision, active: false };
 m.ctxSize = null;
 m.external = false;
 m.error = null;
 m.port = 8081 + models.indexOf(m);
 loadTimers.set(m.id, setTimeout(() => {
  loadTimers.delete(m.id);
  m.status = 'on';
  m.vision = { ...m.vision, active: m.vision.available && (m.vision.fromScript || m.config.visionEnabled) };
  m.ctxSize = ctxSize;
  changed();
 }, 2000));
 changed();
 return { ...m };
}

export const mockApi = {
 listModels: async () => [...models], rescanModels: async () => [...models],
 startModel: async (id: string) => startModel(model(id)),
 stopModel: async (id: string) => {
  const m = model(id);
  clearLoadTimer(id);
  m.status = 'off';
  m.vision = { ...m.vision, active: false };
  m.ctxSize = null;
  m.external = false;
  m.port = null;
  m.error = null;
  changed();
  return { ...m };
 },
 setModelCtx: async (id: string, ctx: number | null): Promise<ModelInfo> => {
  const m = model(id);
  if (ctx !== null && (ctx % 256 !== 0 || ctx < 512 || ctx > (m.maxCtx ?? Infinity))) {
   throw new Error('Tamaño de contexto no válido');
  }
  m.config = { ...m.config, ctxOverride: ctx };
  if (m.status === 'on' || m.status === 'loading') return startModel(m);
  changed();
  return { ...m };
 },
 setModelVision: async (id: string, enabled: boolean) => {
  const m = model(id);
  if (!m.vision.available) throw new Error('Sin mmproj en la carpeta del modelo');
  if (m.vision.fromScript) throw new Error('La visión está activada por tu script');
  m.config = { ...m.config, visionEnabled: enabled };
  if (m.status === 'on' || m.status === 'loading') return startModel(m);
  changed();
  return { ...m };
 },
 updateModelConfig: async (id: string, config: ModelConfig) => { const m = model(id); m.config = config; changed(); return { ...m }; },
 getModelLog: async (id: string) => { model(id); return Array.from({ length: 20 }, (_, i) => `llama-server: ${['loading model', 'initializing CUDA', 'allocating buffers', 'server listening', 'health check OK'][i % 5]} (${i + 1})`).join('\n'); },
 getSettings: async () => settings, saveSettings: async (value: Settings) => { settings = value; return settings; }, detectLlamaServer: async () => settings.llamaServerPath,
 listChats: async () => chats.map(chatMeta).sort((a, b) => b.updatedAt - a.updatedAt),
 getChat: async (id: string) => { const c = chats.find(x => x.id === id); if (!c) throw new Error('Chat no encontrado'); return structuredClone(c); },
 saveChat: async (chat: Chat) => { const c = structuredClone({ ...chat, updatedAt: Date.now() }); chats = [c, ...chats.filter(x => x.id !== c.id)]; return chatMeta(c); },
 deleteChat: async (id: string) => {
  chats = chats.filter(c => c.id !== id);
  for (const path of attachmentData.keys()) if (path.startsWith(attachmentFolder(id))) attachmentData.delete(path);
 },
 saveAttachment: async (chatId: string, _name: string, dataBase64: string, mime: string) => {
  if (!chats.some(chat => chat.id === chatId)) throw new Error('Chat no encontrado');
  const extensions = new Map([['image/png', 'png'], ['image/jpeg', 'jpg'], ['image/webp', 'webp'], ['image/gif', 'gif']]);
  const ext = extensions.get(mime);
  if (!ext) throw new Error('Tipo de imagen no admitido');
  const sizeBytes = atob(dataBase64).length;
  if (sizeBytes > 20_000_000) throw new Error('La imagen supera 20 MB');
  const data = `data:${mime};base64,${dataBase64}`;
  const image = new Image();
  image.src = data;
  await image.decode();
  const path = `${attachmentFolder(chatId)}${crypto.randomUUID()}.${ext}`;
  attachmentData.set(path, data);
  return { path, width: image.naturalWidth, height: image.naturalHeight, sizeBytes };
 },
 readAttachment: async (path: string) => {
  const data = attachmentData.get(path);
  if (!data) throw new Error('Adjunto no encontrado');
  return data;
 },
 sendMessage: async (request: SendRequest) => {
  const images = request.messages.flatMap(message => message.images);
  const error = images.length && !model(request.modelId).vision.active
    ? 'Este modelo no tiene la visión activada.'
    : images.some(path => !attachmentData.has(path)) ? 'Adjunto no encontrado' : null;
  if (error) {
   emit('done', { requestId: request.requestId, cancelled: false, error, stats: null });
   return;
  }
  const start = Date.now(); const reasoning = request.options.effort === 'off' ? '' : 'Primero revisaré la pregunta y organizaré una respuesta clara con ejemplos útiles para el usuario.'; const answer = 'Aquí tienes una propuesta práctica para empezar.\n\n- Revisa los requisitos\n- Prepara los datos\n- Comprueba el resultado\n\n```ts\nfunction saludar(nombre: string) {\n  const mensaje = `Hola, ${nombre}`;\n  return mensaje;\n}\n\nconsole.log(saludar("mundo"));\n```\n\nEspero que te resulte útil.'; const chunks = [...(reasoning.match(/\S+\s*/g) ?? []).map(text => ({ reasoning: text })), ...(answer.match(/\S+\s*/g) ?? []).map(text => ({ content: text }))]; const promptChars = request.messages.reduce((total, message) => total + message.content.length, request.systemPrompt.length); const contextTokens = Math.ceil(promptChars / 4) + chunks.length; let index = 0; const timer = setInterval(() => { const chunk = chunks[index++]; if (chunk) emit('delta', { requestId: request.requestId, ...chunk }); else { clearInterval(timer); timers.delete(request.requestId); emit('done', { requestId: request.requestId, cancelled: false, error: null, stats: { tokens: chunks.length, tokensPerSecond: 41.7, ms: Date.now() - start, contextTokens } }); } }, 25); timers.set(request.requestId, timer); },
 cancelGeneration: async (requestId: string) => { const timer = timers.get(requestId); if (timer) { clearInterval(timer); timers.delete(requestId); emit('done', { requestId, cancelled: true, error: null, stats: null }); } },
 listDelegations: async (limit = 200) => delegations.slice(0, limit), getApiInfo: async () => info, regenerateApiToken: async () => { info = { ...info, token: crypto.randomUUID() }; return info; },
};
