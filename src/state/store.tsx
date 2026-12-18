import { createContext, useContext, useEffect, useMemo, useReducer, useRef } from 'react';
import type React from 'react';
import { api, on } from '../lib/api';
import { attachmentKind, maxAttachments, processAttachment, toInputMessage, visionError } from '../lib/attachments';
import type { PendingAttachment } from '../lib/attachments';
import { effectiveModelContext, formatModelContext } from '../lib/modelContext';
import { shortModelName } from '../lib/modelName';
import type { ApiInfo, Attachment, Chat, ChatMeta, ChatOptions, Delegation, ModelConfig, ModelInfo, Settings } from '../lib/types';

type View = 'chat' | 'delegations' | 'settings';
export type DelegationFilter = 'all' | 'running' | 'done' | 'failed';
interface Toast { id: string; kind: 'info' | 'success' | 'error'; text: string }
type ChatSettings = { systemPrompt: string; temperature: number | null; maxTokens: number | null };
interface UIState { models: ModelInfo[]; chats: ChatMeta[]; activeChat: Chat | null; chatOptions: ChatOptions; draftSystemPrompt: string; delegations: Delegation[]; settings: Settings | null; apiInfo: ApiInfo | null; view: View; delegationFilter: DelegationFilter; sidebarOpen: boolean; modelsPanelOpen: boolean; searchOpen: boolean; selectedModelId: string | null; streaming: { requestId: string; chatId: string } | null; pendingAttachments: PendingAttachment[]; toasts: Toast[] }
interface Actions { newChat(): void; openChat(id: string): Promise<void>; renameChat(id: string, title: string): Promise<void>; togglePin(id: string): Promise<void>; deleteChat(id: string): Promise<void>; sendMessage(text: string): Promise<boolean>; addAttachments(files: File[]): Promise<void>; removeAttachment(id: string): void; clearAttachments(): void; setModelVision(id: string, enabled: boolean): Promise<void>; stopGeneration(): void; regenerate(): Promise<void>; setEffort(effort: string | null): void; saveChatSettings(settings: ChatSettings): void; setSelectedModel(id: string | null): void; startModel(id: string): Promise<void>; stopModel(id: string): Promise<void>; setModelCtx(id: string, ctx: number | null): Promise<void>; updateModelConfig(id: string, config: ModelConfig): Promise<void>; rescanModels(): Promise<void>; getModelLog(id: string): Promise<string>; setView(view: View): void; setDelegationFilter(filter: DelegationFilter): void; toggleSidebar(): void; setModelsPanelOpen(open: boolean): void; setSearchOpen(open: boolean): void; saveSettings(settings: Settings): Promise<void>; detectLlamaServer(): Promise<string | null>; regenerateApiToken(): Promise<void>; toast(kind: Toast['kind'], text: string): void; dismissToast(id: string): void }
function draftOptions(modelId: string | null): ChatOptions {
 let effort: string | null = null;
 try {
  if (modelId) effort = localStorage.getItem(`myai.effort.${modelId}`);
 } catch { /* Storage may be unavailable. */ }
 return { effort, temperature: null, maxTokens: null };
}

function optionsFromChat(chat: Chat): ChatOptions {
 return { effort: chat.effort ?? null, temperature: chat.temperature ?? null, maxTokens: chat.maxTokens ?? null };
}

function selectModel(state: UIState, selectedModelId: string | null): UIState {
 if (state.selectedModelId === selectedModelId) return state;
 const chatOptions = state.activeChat ? state.chatOptions : { ...state.chatOptions, effort: draftOptions(selectedModelId).effort };
 return { ...state, selectedModelId, chatOptions };
}

const initial: UIState = { models: [], chats: [], activeChat: null, chatOptions: draftOptions(null), draftSystemPrompt: '', delegations: [], settings: null, apiInfo: null, view: 'chat', delegationFilter: 'all', sidebarOpen: true, modelsPanelOpen: false, searchOpen: false, selectedModelId: null, streaming: null, pendingAttachments: [], toasts: [] };
type Update = (state: UIState) => UIState;
const context = createContext<{ state: UIState; actions: Actions } | null>(null);
export function StoreProvider({ children }: { children: React.ReactNode }): React.JSX.Element {
 const [state, dispatch] = useReducer((s: UIState, update: Update) => update(s), initial);
 const ref = useRef(state); ref.current = state;
 const update = (fn: Update) => { ref.current = fn(ref.current); dispatch(() => ref.current); };
 const chatOperations = useRef(new Map<string, Promise<unknown>>());
 const withChat = <T,>(id: string, operation: () => Promise<T>): Promise<T> => {
  const queue = chatOperations.current;
  const next = (queue.get(id) ?? Promise.resolve()).then(operation, operation);
  queue.set(id, next);
  const cleanup = () => { if (queue.get(id) === next) queue.delete(id); };
  void next.then(cleanup, cleanup);
  return next;
 };
 const refresh = async () => {
  const chats = await api.listChats();
  update(s => ({ ...s, chats: chats.sort((a, b) => b.updatedAt - a.updatedAt) }));
 };
 const save = async (chat: Chat) => {
  await withChat(chat.id, () => api.saveChat(chat));
  await refresh();
 };
 const actions = useMemo<Actions>(() => {
  const toast = (kind: Toast['kind'], text: string) => { const id = crypto.randomUUID(); update(s => ({ ...s, toasts: [...s.toasts, { id, kind, text }] })); setTimeout(() => update(s => ({ ...s, toasts: s.toasts.filter(t => t.id !== id) })), 4000); };
  const fail = (e: unknown) => toast('error', String(e));
  const persistChatOptions = (id: string, patch: Partial<ChatOptions & ChatSettings>) => {
   void withChat(id, async () => {
    const saved = await api.getChat(id);
    await api.saveChat({ ...saved, ...patch });
   }).then(refresh).catch(fail);
  };
  let starting = false;
  let draftChat: Promise<Chat> | null = null;
  const clearAttachments = () => update(s => ({ ...s, pendingAttachments: [] }));
  const removeAttachment = (id: string) => update(s => ({
   ...s, pendingAttachments: s.pendingAttachments.filter(item => item.id !== id),
  }));
  const createDraft = (current: UIState, title: string): Chat => {
   const time = Date.now();
   return {
    ...current.chatOptions, id: crypto.randomUUID(), title: title.slice(0, 40),
    pinned: false, createdAt: time, updatedAt: time, modelId: current.selectedModelId,
    systemPrompt: current.draftSystemPrompt, messages: [],
   };
  };
  const attachmentChat = async (title: string) => {
   const current = ref.current;
   if (current.activeChat) return current.activeChat;
   if (!draftChat) {
    const chat = createDraft(current, title);
    const pending = withChat(chat.id, () => api.saveChat(chat)).then(() => chat);
    draftChat = pending;
    void pending.catch(() => { if (draftChat === pending) draftChat = null; });
   }
   return draftChat;
  };
  const addAttachments = async (files: File[]) => {
   const current = ref.current;
   if (starting) return;
   const supported = files.filter(file => {
    if (attachmentKind(file)) return true;
    toast('error', `${file.name} · Tipo de archivo no admitido.`);
    return false;
   });
   const available = maxAttachments - current.pendingAttachments.length;
   if (supported.length > available) toast('error', 'Puedes adjuntar hasta 10 archivos por mensaje.');
   const jobs = supported.slice(0, available).map(file => ({ file, id: crypto.randomUUID() }));
   const contains = (id: string) => ref.current.pendingAttachments.some(item => item.id === id);
   update(s => ({
    ...s, pendingAttachments: [...s.pendingAttachments, ...jobs.map(({ file, id }) => ({ id, name: file.name }))],
   }));
   for (const { file, id } of jobs) {
    if (!contains(id)) continue;
    let ids: string[] = [id];
    try {
     const { models, selectedModelId } = ref.current;
     const visionActive = models.find(model => model.id === selectedModelId)?.vision?.active === true;
     const result = await processAttachment(file, id, visionActive);
     if (!contains(id)) continue;
     const limit = maxAttachments - ref.current.pendingAttachments.length + 1;
     if (result.length > limit) toast('error', 'Puedes adjuntar hasta 10 archivos por mensaje.');
     const accepted = result.slice(0, limit);
     ids = accepted.map(({ attachment }) => attachment.id);
     update(s => ({
      ...s, pendingAttachments: s.pendingAttachments.flatMap(item => item.id === id
       ? accepted.map(({ attachment }) => ({ id: attachment.id, name: attachment.name }))
       : [item]),
     }));
     for (const { attachment, dataBase64 } of accepted) {
      if (!contains(attachment.id)) continue;
      if (dataBase64) {
       const chat = await attachmentChat(file.name);
       if (!contains(attachment.id)) continue;
       const saved = await withChat(chat.id, () => api.saveAttachment(chat.id, attachment.name, dataBase64, attachment.mime));
       attachment.imagePath = saved.path;
       attachment.width = saved.width;
       attachment.height = saved.height;
       attachment.sizeBytes = saved.sizeBytes;
      }
      update(s => ({
       ...s, pendingAttachments: s.pendingAttachments.map(item => item.id === attachment.id ? { ...item, attachment } : item),
      }));
     }
    } catch (e) {
     if (ids.some(contains)) {
      update(s => ({ ...s, pendingAttachments: s.pendingAttachments.filter(item => !ids.includes(item.id) || item.attachment) }));
      toast('error', `${file.name} · ${e instanceof Error ? e.message : String(e)}`);
     }
    }
   }
  };
  const send = async (text: string, regenerate?: { chat: Chat; attachments?: Attachment[] }) => {
   const current = ref.current;
   if (starting || current.streaming) throw new Error('Ya hay una generación en curso');
   const { selectedModelId: modelId, chatOptions, activeChat } = current;
   const model = current.models.find(item => item.id === modelId);
   if (!modelId || model?.status !== 'on') throw new Error('Enciende y selecciona un modelo');
   if (!regenerate && current.pendingAttachments.some(item => !item.attachment)) throw new Error('Espera a que se procesen los adjuntos.');
   const attachments = regenerate
    ? regenerate.attachments ?? []
    : current.pendingAttachments.flatMap(item => item.attachment ? [item.attachment] : []);
   if (!text && !attachments.length) return false;
   const time = Date.now();
   const title = text || attachments[0]?.name || 'Nuevo chat';
   const user = { id: crypto.randomUUID(), role: 'user' as const, content: text, createdAt: time,
    ...(attachments.length ? { attachments } : {}) };
   const history = [...((regenerate?.chat ?? activeChat)?.messages ?? []), user];
   const messages = history.map(toInputMessage);
   if (!model.vision?.active && messages.some(message => message.images.length)) throw new Error(visionError);
   starting = true;
   let withUser: Chat;
   try {
    const base = regenerate?.chat ?? activeChat ?? (draftChat ? await draftChat : createDraft(current, title));
    withUser = {
     ...base, ...chatOptions, modelId, updatedAt: time, messages: history,
     title: activeChat ? base.title : title.slice(0, 40),
     systemPrompt: activeChat ? base.systemPrompt : current.draftSystemPrompt,
    };
    await save(withUser);
   } finally {
    starting = false;
   }
   const requestId = crypto.randomUUID();
   const latest = ref.current;
   const sameComposer = latest.activeChat?.id === activeChat?.id;
   const options = sameComposer ? {
    ...latest.chatOptions,
    effort: latest.selectedModelId === modelId ? latest.chatOptions.effort : chatOptions.effort,
   } : chatOptions;
   const systemPrompt = sameComposer ? latest.activeChat?.systemPrompt ?? latest.draftSystemPrompt : withUser.systemPrompt;
   const chat: Chat = {
    ...withUser, ...options, systemPrompt,
    messages: [...withUser.messages, {
     id: crypto.randomUUID(), role: 'assistant', content: '', modelId,
     modelName: model?.name ?? modelId, createdAt: time,
    }],
   };
   draftChat = null;
   update(s => ({ ...s, activeChat: chat, chatOptions: options, draftSystemPrompt: '',
    pendingAttachments: regenerate ? s.pendingAttachments : [], view: 'chat', streaming: { requestId, chatId: chat.id } }));
   if (!activeChat && (options.effort !== chatOptions.effort || options.temperature !== chatOptions.temperature
      || options.maxTokens !== chatOptions.maxTokens || systemPrompt !== withUser.systemPrompt)) {
    persistChatOptions(chat.id, { ...options, systemPrompt });
   }
   try {
    await api.sendMessage({ requestId, modelId, systemPrompt: chat.systemPrompt, options, messages });
   } catch (e) {
    update(s => ({ ...s, streaming: null, activeChat: s.activeChat?.id === chat.id ? withUser : s.activeChat }));
    fail(e);
   }
   return true;
  };
  return {
   toast, dismissToast: id => { try { update(s => ({ ...s, toasts: s.toasts.filter(t => t.id !== id) })); } catch (e) { fail(e); } },
   addAttachments, removeAttachment, clearAttachments,
   newChat: () => { try { draftChat = null; update(s => ({ ...s, activeChat: null, pendingAttachments: [], chatOptions: draftOptions(s.selectedModelId), draftSystemPrompt: '', view: 'chat' })); } catch (e) { fail(e); } },
   openChat: async id => { try { const chat = await withChat(id, () => api.getChat(id)); draftChat = null; update(s => ({ ...s, activeChat: chat, pendingAttachments: [], chatOptions: optionsFromChat(chat), draftSystemPrompt: '', view: 'chat', selectedModelId: chat.modelId ?? s.models.find(m => m.status === 'on')?.id ?? null })); } catch (e) { fail(e); } },
   renameChat: async (id, title) => {
    try {
     await withChat(id, async () => {
      const chat = await api.getChat(id);
      await api.saveChat({ ...chat, title });
     });
     await refresh();
     update(s => ({ ...s, activeChat: s.activeChat?.id === id ? { ...s.activeChat, title } : s.activeChat }));
    } catch (e) { fail(e); }
   },
   togglePin: async id => {
    try {
     const pinned = await withChat(id, async () => {
      const chat = await api.getChat(id);
      await api.saveChat({ ...chat, pinned: !chat.pinned });
      return !chat.pinned;
     });
     await refresh();
     update(s => ({ ...s, activeChat: s.activeChat?.id === id ? { ...s.activeChat, pinned } : s.activeChat }));
    } catch (e) { fail(e); }
   },
   deleteChat: async id => { try { await withChat(id, () => api.deleteChat(id)); await refresh(); update(s => s.activeChat?.id === id ? { ...s, activeChat: null, pendingAttachments: [], chatOptions: draftOptions(s.selectedModelId), draftSystemPrompt: '' } : s); } catch (e) { fail(e); } },
   sendMessage: async text => { try { return await send(text); } catch (e) { fail(e); return false; } },
   stopGeneration: () => { try { const id = ref.current.streaming?.requestId; if (id) void api.cancelGeneration(id).catch(fail); } catch (e) { fail(e); } },
   regenerate: async () => { try { const chat = ref.current.activeChat; if (!chat) return; const messages = [...chat.messages]; if (messages[messages.length - 1]?.role === 'assistant') messages.pop(); const last = messages.pop(); if (!last || last.role !== 'user') throw new Error('No hay mensaje para regenerar'); await send(last.content, { chat: { ...chat, messages }, attachments: last.attachments }); } catch (e) { fail(e); } },
   setEffort: effort => {
    const { activeChat, selectedModelId } = ref.current;
    try {
     if (selectedModelId) {
      const key = `myai.effort.${selectedModelId}`;
      if (effort === null) localStorage.removeItem(key);
      else localStorage.setItem(key, effort);
     }
    } catch { /* Storage may be unavailable. */ }
    update(s => ({
     ...s, chatOptions: { ...s.chatOptions, effort },
     activeChat: activeChat ? { ...activeChat, effort } : null,
    }));
    if (activeChat) persistChatOptions(activeChat.id, { effort });
   },
   saveChatSettings: settings => {
    const { systemPrompt, temperature, maxTokens } = settings;
    const chat = ref.current.activeChat;
    update(s => ({
     ...s, chatOptions: { ...s.chatOptions, temperature, maxTokens },
     draftSystemPrompt: chat ? '' : systemPrompt,
     activeChat: chat ? { ...chat, ...settings } : null,
    }));
    if (chat) persistChatOptions(chat.id, settings);
   },
   setSelectedModel: id => update(s => selectModel(s, id)),
   setModelVision: async (id, enabled) => {
    try { await api.setModelVision(id, enabled); } catch (e) { fail(e); }
   },
   setModelCtx: async (id, ctx) => {
    const wasOff = ref.current.models.find(model => model.id === id)?.status === 'off';
    try {
     const model = await api.setModelCtx(id, ctx);
     if (wasOff) {
      toast('success', `Contexto de ${shortModelName(model.name)}: ${formatModelContext(effectiveModelContext(model))}`);
     }
    } catch (e) { fail(e); }
   },
   startModel: async id => { try { await api.startModel(id); } catch (e) { fail(e); } }, stopModel: async id => { try { await api.stopModel(id); } catch (e) { fail(e); } }, updateModelConfig: async (id, config) => { try { await api.updateModelConfig(id, config); } catch (e) { fail(e); } },
   rescanModels: async () => { try { const models = await api.rescanModels(); update(s => ({ ...s, models })); } catch (e) { fail(e); } }, getModelLog: async id => { try { return await api.getModelLog(id); } catch (e) { fail(e); return ''; } },
   setView: view => { try { update(s => ({ ...s, view })); } catch (e) { fail(e); } }, setDelegationFilter: delegationFilter => { try { update(s => ({ ...s, delegationFilter })); } catch (e) { fail(e); } }, toggleSidebar: () => { try { update(s => ({ ...s, sidebarOpen: !s.sidebarOpen })); } catch (e) { fail(e); } }, setModelsPanelOpen: modelsPanelOpen => { try { update(s => ({ ...s, modelsPanelOpen })); } catch (e) { fail(e); } }, setSearchOpen: searchOpen => { try { update(s => ({ ...s, searchOpen })); } catch (e) { fail(e); } },
   saveSettings: async settings => { try { const result = await api.saveSettings(settings); const models = await api.listModels(); update(s => ({ ...s, settings: result, models })); } catch (e) { fail(e); } }, detectLlamaServer: async () => { try { return await api.detectLlamaServer(); } catch (e) { fail(e); return null; } }, regenerateApiToken: async () => { try { const apiInfo = await api.regenerateApiToken(); update(s => ({ ...s, apiInfo })); } catch (e) { fail(e); } },
  };
 }, []);
 useEffect(() => { let alive = true; const unsubs: (() => void)[] = []; const add = (p: Promise<() => void>) => { void p.then(fn => { if (alive) unsubs.push(fn); else fn(); }).catch(e => actions.toast('error', String(e))); };
  add(on.modelsChanged(models => update(s => selectModel({ ...s, models }, s.selectedModelId ?? models.find(m => m.status === 'on')?.id ?? null))));
  add(on.delegationsChanged(d => update(s => ({ ...s, delegations: [d, ...s.delegations.filter(x => x.id !== d.id)].sort((a, b) => b.createdAt - a.createdAt) }))));
  add(on.chatDelta(delta => update(s => { if (s.streaming?.requestId !== delta.requestId || s.activeChat?.id !== s.streaming.chatId) return s; const chat = s.activeChat; const messages = [...chat.messages]; const last = messages.length - 1; if (last < 0) return s; messages[last] = { ...messages[last], content: messages[last].content + (delta.content ?? ''), reasoning: (messages[last].reasoning ?? '') + (delta.reasoning ?? '') }; return { ...s, activeChat: { ...chat, messages } }; })));
  add(on.chatDone(done => {
   const s = ref.current;
   if (s.streaming?.requestId !== done.requestId) return;
   const chat = s.activeChat;
   if (chat?.id !== s.streaming.chatId) {
    update(current => ({ ...current, streaming: null }));
    return;
   }
   const messages = [...chat.messages];
   const last = messages.length - 1;
   if (last >= 0) messages[last] = { ...messages[last], ...(done.stats ? { stats: done.stats } : {}), ...(done.error ? { error: done.error } : {}) };
   update(current => ({ ...current, activeChat: { ...chat, messages }, streaming: null }));
   void withChat(chat.id, async () => {
    const saved = await api.getChat(chat.id);
    await api.saveChat({ ...saved, messages });
   }).then(refresh).catch(e => actions.toast('error', String(e)));
  }));
  void Promise.all([api.listModels(), api.listChats(), api.listDelegations(), api.getSettings(), api.getApiInfo()]).then(([models, chats, delegations, settings, apiInfo]) => { if (alive) update(s => selectModel({ ...s, models, chats: chats.sort((a, b) => b.updatedAt - a.updatedAt), delegations, settings, apiInfo }, s.selectedModelId ?? models.find(m => m.status === 'on')?.id ?? null)); }).catch(e => actions.toast('error', String(e)));
  return () => { alive = false; unsubs.forEach(fn => fn()); };
 }, [actions]);
 return <context.Provider value={{ state, actions }}>{children}</context.Provider>;
}
export function useStore(): { state: UIState; actions: Actions } { const value = useContext(context); if (!value) throw new Error('StoreProvider missing'); return value; }
