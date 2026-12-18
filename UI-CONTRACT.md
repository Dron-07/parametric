# Contrato interno de la interfaz (complementa SPEC.md §7)

Cuatro tareas escriben la interfaz en paralelo. Cada una solo crea los archivos que le tocan y
usa lo de las demás a través de estas firmas exactas. No modifiques este archivo.

Ya existen: `src/lib/types.ts` (tipos de SPEC §1) y `src/styles/tokens.css` (tokens de SPEC §7).

## Reglas comunes

- React 19 + TypeScript estricto (`noUnusedLocals`, `noUnusedParameters`). Usa `import type` para tipos.
- Cada componente `src/components/X.tsx` importa su propio `src/components/X.css`. Clases con prefijo
  del componente en kebab-case (`.chat-list__row`, `.composer__send`) para que no choquen.
- Solo variables de `tokens.css` para colores, radios, espacios, fuentes y duraciones.
- Iconos: `lucide-react`, `size={16} strokeWidth={1.75}`.
- Textos en español, frase en minúscula inicial.

## Tarea A — `src/lib/api.ts`, `src/lib/mock.ts`, `src/state/store.tsx`

`src/lib/api.ts` exporta `api` (objeto con un método async por comando de SPEC §2, nombres en camelCase:
`listModels, rescanModels, startModel(id), stopModel(id), updateModelConfig(id, config), getModelLog(id),
getSettings, saveSettings(settings), detectLlamaServer, listChats, getChat(id), saveChat(chat), deleteChat(id),
sendMessage({requestId, modelId, systemPrompt, messages}), cancelGeneration(requestId), listDelegations(limit?),
getApiInfo, regenerateApiToken`) y `on` (objeto con `modelsChanged(cb)`, `chatDelta(cb)`, `chatDone(cb)`,
`delegationsChanged(cb)`, cada uno devuelve `Promise<() => void>` para desuscribirse) y `isTauri: boolean`.

`src/state/store.tsx` exporta:

```ts
export type View = "chat" | "delegations" | "settings";
export type DelegationFilter = "all" | "running" | "done" | "failed"; // running = queued|running
export interface Toast { id: string; kind: "info" | "success" | "error"; text: string }

export interface UIState {
  models: ModelInfo[];
  chats: ChatMeta[];
  activeChat: Chat | null;          // null = chat nuevo vacío
  delegations: Delegation[];
  settings: Settings | null;
  apiInfo: ApiInfo | null;
  view: View;
  delegationFilter: DelegationFilter;
  sidebarOpen: boolean;
  modelsPanelOpen: boolean;
  searchOpen: boolean;
  selectedModelId: string | null;   // modelo del compositor
  streaming: { requestId: string; chatId: string } | null;
  toasts: Toast[];
}

export interface Actions {
  newChat(): void;
  openChat(id: string): Promise<void>;
  renameChat(id: string, title: string): Promise<void>;
  togglePin(id: string): Promise<void>;
  deleteChat(id: string): Promise<void>;
  sendMessage(text: string): Promise<void>;
  stopGeneration(): void;
  regenerate(): Promise<void>;      // rehace la última respuesta del chat activo
  setSelectedModel(id: string | null): void;
  startModel(id: string): Promise<void>;
  stopModel(id: string): Promise<void>;
  updateModelConfig(id: string, config: ModelConfig): Promise<void>;
  rescanModels(): Promise<void>;
  getModelLog(id: string): Promise<string>;
  setView(view: View): void;
  setDelegationFilter(filter: DelegationFilter): void;
  toggleSidebar(): void;
  setModelsPanelOpen(open: boolean): void;
  setSearchOpen(open: boolean): void;
  saveSettings(settings: Settings): Promise<void>;
  detectLlamaServer(): Promise<string | null>;
  regenerateApiToken(): Promise<void>;
  toast(kind: Toast["kind"], text: string): void;   // se cierra sola a los 4 s
  dismissToast(id: string): void;
}

export function StoreProvider(props: { children: React.ReactNode }): React.JSX.Element;
export function useStore(): { state: UIState; actions: Actions };
```

Comportamiento: al montar carga modelos, chats, delegadas, ajustes y apiInfo, y se suscribe a los
eventos. `selectedModelId` por defecto: el modelo del chat activo, si no el primero encendido.
Si una acción falla, `toast("error", mensaje)`.

## Tarea B — primitivas + navegación

Archivos: `StatusDot`, `Switch`, `Modal`, `Menu`, `Toasts`, `Sidebar`, `ChatList`, `SearchModal`,
`Header` (cada uno `.tsx` + `.css`) y `src/styles/base.css` (reset, html/body, scrollbars, foco, reduced-motion).

Firmas que usan las otras tareas:

```ts
// StatusDot: verde on, rojo off, ámbar con pulso loading/queued/running, rojo error; "busy" = lavanda con pulso
export function StatusDot(p: { status: ModelStatus | DelegationStatus | "busy"; size?: number }): JSX.Element;
export function Switch(p: { checked: boolean; onChange(next: boolean): void; disabled?: boolean; label: string }): JSX.Element;
export function Modal(p: { open: boolean; title: string; onClose(): void; children: React.ReactNode; width?: number }): JSX.Element | null;
export function Menu(p: { items: { label: string; icon?: React.ReactNode; danger?: boolean; onSelect(): void }[]; onClose(): void }): JSX.Element;
export function Toasts(): JSX.Element;          // lee state.toasts
export function Sidebar(): JSX.Element;          // incluye ChatList; ancho 260
export function SearchModal(): JSX.Element;      // abierto según state.searchOpen
export function Header(): JSX.Element;           // 48px, vista chat
```

## Tarea C — conversación

Archivos: `ChatView`, `EmptyChat`, `Composer`, `Markdown` (`.tsx` + `.css`) y `src/styles/highlight.css`.

```ts
export function ChatView(): JSX.Element;   // si activeChat es null o no tiene mensajes, muestra <EmptyChat/>
export function Composer(p: { centered?: boolean }): JSX.Element;
export function Markdown(p: { text: string }): JSX.Element;  // react-markdown + remark-gfm + rehype-highlight, botón copiar en bloques de código
```

## Tarea D — paneles, vistas y arranque

Archivos: `ModelsPanel`, `DelegationsView`, `SettingsView` (`.tsx` + `.css`), `src/App.tsx`, `src/App.css`
(reemplazar), `src/main.tsx`; borrar `src/assets/react.svg`; `<title>Local AI</title>` en `index.html`.

```ts
export function ModelsPanel(): JSX.Element;      // 320px, se desliza según state.modelsPanelOpen
export function DelegationsView(): JSX.Element;
export function SettingsView(): JSX.Element;
```

`App.tsx`: rejilla `Sidebar | principal | ModelsPanel`; principal = `Header` + `ChatView` si `view === "chat"`,
si no `DelegationsView` / `SettingsView`. Monta `SearchModal` y `Toasts`. Atajos globales: Ctrl+N, Ctrl+K,
Ctrl+B, Ctrl+M, Esc. `main.tsx`: importa `@fontsource-variable/inter`, `@fontsource/geist-mono`,
`./styles/tokens.css`, `./styles/base.css`, `./styles/highlight.css`, y renderiza `<StoreProvider><App/></StoreProvider>`.
`Markdown` (de la tarea C) se reutiliza para la salida de las delegadas.
