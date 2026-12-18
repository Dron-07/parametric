import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { inTauri } from './appWindow';
import { mockApi, mockOn } from './mock';
import type { ApiInfo, Chat, ChatMeta, ChatOptions, Delegation, Message, MessageStats, ModelConfig, ModelInfo, Settings } from './types';

export type Delta = { requestId: string; content?: string; reasoning?: string };
export type Done = { requestId: string; cancelled: boolean; error: string | null; stats: MessageStats | null };
export type InputMessage = Pick<Message, 'role' | 'content'> & { images: string[] };
export type SendRequest = { requestId: string; modelId: string; systemPrompt: string; messages: InputMessage[]; options: ChatOptions };
export type SavedAttachment = { path: string; width: number; height: number; sizeBytes: number };
const realApi = {
  listModels: () => invoke<ModelInfo[]>('list_models'), rescanModels: () => invoke<ModelInfo[]>('rescan_models'),
  startModel: (id: string) => invoke<ModelInfo>('start_model', { id }), stopModel: (id: string) => invoke<ModelInfo>('stop_model', { id }),
  updateModelConfig: (id: string, config: ModelConfig) => invoke<ModelInfo>('update_model_config', { id, config }),
  setModelCtx: (id: string, ctx: number | null) => invoke<ModelInfo>('set_model_ctx', { id, ctx }),
  setModelVision: (id: string, enabled: boolean) => invoke<ModelInfo>('set_model_vision', { id, enabled }),
  getModelLog: (id: string) => invoke<string>('get_model_log', { id }), getSettings: () => invoke<Settings>('get_settings'),
  saveSettings: (settings: Settings) => invoke<Settings>('save_settings', { settings }), detectLlamaServer: () => invoke<string | null>('detect_llama_server'),
  listChats: () => invoke<ChatMeta[]>('list_chats'), getChat: (id: string) => invoke<Chat>('get_chat', { id }),
  saveChat: (chat: Chat) => invoke<ChatMeta>('save_chat', { chat }), deleteChat: (id: string) => invoke<void>('delete_chat', { id }),
  saveAttachment: (chatId: string, name: string, dataBase64: string, mime: string) =>
    invoke<SavedAttachment>('save_attachment', { chatId, name, dataBase64, mime }),
  readAttachment: (path: string) => invoke<string>('read_attachment', { path }),
  sendMessage: ({ requestId, modelId, systemPrompt, messages, options }: SendRequest) =>
    invoke<void>('send_message', { requestId, modelId, systemPrompt, messages, options }),
  cancelGeneration: (requestId: string) => invoke<void>('cancel_generation', { requestId }),
  listDelegations: (limit?: number) => invoke<Delegation[]>('list_delegations', { limit }), getApiInfo: () => invoke<ApiInfo>('get_api_info'),
  regenerateApiToken: () => invoke<ApiInfo>('regenerate_api_token'),
};
const subscribe = <T,>(name: string, cb: (payload: T) => void) => listen<T>(name, event => cb(event.payload));
const realOn = { modelsChanged: (cb: (v: ModelInfo[]) => void) => subscribe('models://changed', cb), chatDelta: (cb: (v: Delta) => void) => subscribe('chat://delta', cb), chatDone: (cb: (v: Done) => void) => subscribe('chat://done', cb), delegationsChanged: (cb: (v: Delegation) => void) => subscribe('delegations://changed', cb) };
export const api: typeof realApi = inTauri ? realApi : mockApi;
export const on: typeof realOn = inTauri ? realOn : mockOn;
