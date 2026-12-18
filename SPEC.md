# Local AI — especificación v1

App de escritorio Windows (Tauri 2 + React 19 + TypeScript + Vite) para usar modelos GGUF locales
mediante `llama-server` (llama.cpp). Tres piezas, cada una con dueño de archivos distinto:

| Pieza | Carpeta | Dueño |
|---|---|---|
| Backend Rust | `src-tauri/**` | agente backend |
| Interfaz React | `src/**`, `index.html`, `package.json`, `vite.config.ts` | agente frontend |
| Servidor MCP para Claude | `mcp-server/**` | agente MCP |

Nadie toca archivos de otra pieza. Este archivo (SPEC.md) es el contrato: no lo modifiques.

Entorno real del usuario: Windows 11, RTX 3050 4 GB VRAM, `llama-server` en el PATH
(winget, build 13132), modelos `.gguf` en `%USERPROFILE%\models` (subcarpetas) y `%USERPROFILE%\modelos`.
Hay modelos divididos en partes (`X-00001-of-00002.gguf`, `X-00002-of-00002.gguf`).

---

## 1. Tipos compartidos (JSON en camelCase en el lado TS; en Rust usar `#[serde(rename_all = "camelCase")]`)

```ts
type ModelStatus = "off" | "loading" | "on" | "error";

interface ModelConfig {
  ctxSize: number;          // por defecto 8192
  gpuLayers: number | null; // null = no pasar -ngl (deja el valor por defecto de llama-server)
  extraArgs: string;        // argumentos extra, troceados estilo shell; por defecto ""
}

interface ModelInfo {
  id: string;          // estable: hex de los primeros 12 caracteres del SHA-1 de la ruta absoluta en minúsculas del primer fichero
  name: string;        // nombre de fichero sin ".gguf" y sin el sufijo "-00001-of-0000N"
  path: string;        // ruta absoluta del primer fichero (parte 1 si está dividido)
  sizeBytes: number;   // suma de todas las partes
  parts: number;       // 1 si no está dividido
  folder: string;      // carpeta raíz configurada donde se encontró
  status: ModelStatus;
  busy: boolean;       // true mientras genera (chat o delegada)
  port: number | null; // puerto de su llama-server si status es "loading" | "on"
  error: string | null;// mensaje corto si status es "error"
  config: ModelConfig;
}

interface Settings {
  llamaServerPath: string; // por defecto: resultado de `where llama-server`, si no "llama-server"
  modelDirs: string[];     // por defecto [%USERPROFILE%\models, %USERPROFILE%\modelos] (solo las que existan)
  basePort: number;        // 8081: primer puerto para llama-server; se busca el siguiente libre
  apiPort: number;         // 47821: API HTTP local para el MCP
}

interface Message {
  id: string;                     // uuid
  role: "user" | "assistant";
  content: string;
  reasoning?: string;             // texto de razonamiento (reasoning_content) si el modelo lo emite
  modelId?: string;               // solo assistant
  modelName?: string;             // solo assistant (por si el modelo desaparece)
  createdAt: number;              // ms unix
  stats?: { tokens: number; tokensPerSecond: number; ms: number };
  error?: string;                 // si la generación falló
}

interface ChatMeta {
  id: string; title: string; pinned: boolean;
  createdAt: number; updatedAt: number; modelId: string | null;
}
interface Chat extends ChatMeta { systemPrompt: string; messages: Message[]; }

type DelegationStatus = "queued" | "running" | "done" | "failed";
interface Delegation {
  id: string; title: string; prompt: string; system: string | null;
  modelId: string; modelName: string;
  status: DelegationStatus;
  source: "claude" | "app";
  createdAt: number; startedAt: number | null; finishedAt: number | null;
  output: string | null; error: string | null;
  tokens: number | null; tokensPerSecond: number | null;
}

interface ApiInfo { port: number; token: string; mcpCommand: string; }
```

## 2. Comandos Tauri (`invoke(nombre, args)`; args en camelCase)

| Comando | Args | Devuelve | Notas |
|---|---|---|---|
| `list_models` | – | `ModelInfo[]` | ordenados por nombre |
| `rescan_models` | – | `ModelInfo[]` | vuelve a escanear carpetas; conserva estado de los encendidos |
| `start_model` | `{ id }` | `ModelInfo` | devuelve enseguida con status "loading"; el resto llega por evento |
| `stop_model` | `{ id }` | `ModelInfo` | mata el proceso; status "off" |
| `update_model_config` | `{ id, config: ModelConfig }` | `ModelInfo` | se aplica en el siguiente encendido |
| `get_model_log` | `{ id }` | `string` | últimas 300 líneas de stdout+stderr del proceso |
| `get_settings` | – | `Settings` | |
| `save_settings` | `{ settings: Settings }` | `Settings` | guarda y re-escanea |
| `detect_llama_server` | – | `string \| null` | ruta encontrada con `where llama-server` |
| `list_chats` | – | `ChatMeta[]` | ordenados por `updatedAt` desc |
| `get_chat` | `{ id }` | `Chat` | |
| `save_chat` | `{ chat: Chat }` | `ChatMeta` | crea o sobrescribe; el backend pone `updatedAt` |
| `delete_chat` | `{ id }` | `void` | |
| `send_message` | `{ requestId, modelId, systemPrompt, messages: {role, content}[] }` | `void` | arranca la generación en streaming; ver eventos `chat://*`. `requestId` lo genera el frontend (uuid) |
| `cancel_generation` | `{ requestId }` | `void` | corta el stream; se emite `chat://done` con `cancelled: true` |
| `list_delegations` | `{ limit?: number }` | `Delegation[]` | más recientes primero, por defecto 200 |
| `get_api_info` | – | `ApiInfo` | `mcpCommand` = comando listo para copiar (ver §5) |
| `regenerate_api_token` | – | `ApiInfo` | |

Errores: los comandos devuelven `Result<T, String>`; el frontend muestra el texto en un toast.

## 3. Eventos (`listen(nombre)`)

| Evento | Payload |
|---|---|
| `models://changed` | `ModelInfo[]` (lista completa, cada vez que cambia status/busy/config) |
| `chat://delta` | `{ requestId, content?: string, reasoning?: string }` |
| `chat://done` | `{ requestId, cancelled: boolean, error: string \| null, stats: { tokens, tokensPerSecond, ms } \| null }` |
| `delegations://changed` | `Delegation` (alta o actualización de una) |

## 4. Comportamiento del backend

- **Descubrimiento:** recorrer cada `modelDir` recursivamente (máx. 4 niveles) buscando `*.gguf`.
  Ignorar ficheros cuyo nombre contenga `mmproj`. Agrupar partes `-NNNNN-of-MMMMM.gguf` en un solo modelo
  (path = parte 00001). Configs por modelo persistidas por `id`.
- **Encender:** puerto libre desde `basePort`. Lanzar
  `llamaServerPath -m <path> --host 127.0.0.1 --port <p> -c <ctxSize> [-ngl <gpuLayers>] --jinja <extraArgs…>`
  sin ventana (`CREATE_NO_WINDOW`), capturando stdout/stderr en un búfer circular (300 líneas) y en
  `<appData>/logs/<id>.log`. Asignar el proceso a un Job Object de Windows con `KILL_ON_JOB_CLOSE`
  para que los llama-server mueran si la app se cierra o se cuelga. Sondear `GET /health` cada 500 ms:
  200 → "on". Si el proceso termina antes → "error" con la última línea relevante del log. Tiempo máximo 10 min.
- **Apagar:** matar el proceso → "off". Al cerrar la app, matar todos.
- **Chat:** `POST http://127.0.0.1:<port>/v1/chat/completions` con `stream: true`,
  `messages` = system (si no vacío) + historial. Parsear SSE (`data: …`, terminar en `[DONE]`).
  `choices[0].delta.content` → `content`, `choices[0].delta.reasoning_content` → `reasoning`.
  Estadísticas: del objeto `timings` del último chunk si existe (`predicted_n`, `predicted_per_second`),
  si no, contar chunks y medir tiempo. Poner `busy` mientras dura. Si el modelo no está "on" → error.
- **Persistencia** en el directorio de datos de la app (`app_data_dir`, = `%APPDATA%\com.sergi.localai`):
  `settings.json`, `model-configs.json`, `chats/<id>.json`, `delegations.json` (máx. 500, recortar los
  más antiguos), `api.json` (`{ "port": 47821, "token": "<32 bytes hex aleatorios>" }`), `logs/`.
  Escrituras atómicas (escribir a `.tmp` y renombrar).
- **Delegadas** (ver §5): se guardan, y cada cambio emite `delegations://changed`.

## 5. API HTTP local (para el MCP)

Servidor axum en `127.0.0.1:<apiPort>`, solo loopback. Todas las rutas salvo `/api/health` exigen
`Authorization: Bearer <token>` (401 si no). Respuestas JSON camelCase.

| Ruta | Cuerpo | Respuesta |
|---|---|---|
| `GET /api/health` | – | `{ ok: true, app: "localai", version }` |
| `GET /api/models` | – | `ModelInfo[]` |
| `POST /api/models/{id}/start` | – | `ModelInfo` (espera hasta "on" o "error", máx. 10 min) |
| `POST /api/models/{id}/stop` | – | `ModelInfo` |
| `POST /api/delegate` | `{ title, prompt, system?, model?, startIfOff?: bool (def. true), maxTokens?, temperature? }` | `Delegation` final (espera a que termine; máx. 15 min) |
| `GET /api/delegations?limit=50` | – | `Delegation[]` |
| `GET /api/delegations/{id}` | – | `Delegation` o 404 |

Selección de modelo en `/api/delegate`: si `model` viene, buscar por `id` exacto o por `name` que contenga
el texto (sin distinguir mayúsculas); si está apagado y `startIfOff`, encenderlo y esperar.
Si no viene `model`: el primer modelo "on" que no esté `busy`, si no el primero "on".
Si no hay ninguno: 409 `{ error: "No hay ningún modelo encendido. Enciende uno en Local AI o indica 'model'." }`.
La delegada pasa por queued → running → done/failed, con `source: "claude"`. Generación sin streaming
(`stream: false`) contra el llama-server del modelo; contenido = `choices[0].message.content`.

`mcpCommand` = `claude mcp add localai -- node "<ruta absoluta a mcp-server/dist/index.js>"`; en
desarrollo, resolver la ruta como `<carpeta del proyecto>/mcp-server/dist/index.js` (usar
`env!("CARGO_MANIFEST_DIR")/../mcp-server/dist/index.js` canonicalizada).

## 6. Servidor MCP (`mcp-server/`)

Node ≥ 20, TypeScript, `@modelcontextprotocol/sdk`, transporte stdio. Lee `%APPDATA%\com.sergi.localai\api.json`
en cada llamada (puerto + token). Herramientas:

- `list_local_models()` → tabla de modelos con id, nombre, estado, tamaño.
- `delegate_task({ title, prompt, system?, model?, start_if_off?, max_tokens?, temperature? })` → llama a
  `POST /api/delegate` y devuelve el `output` (o el error) más una línea de metadatos (modelo, tokens, tiempo).
- `get_delegation({ id })`.

Si la app no responde: error claro "Local AI no está abierta". Descripciones de las herramientas pensadas
para que Claude sepa cuándo delegar (tareas acotadas y autocontenidas: resúmenes, borradores, clasificación,
extracción, tests sencillos, traducciones).

## 7. Diseño de la interfaz

### Tokens (CSS variables en `src/styles/tokens.css`)

```
--bg-base:#0E0F11; --bg-sidebar:#131416; --bg-surface:#18191C; --bg-elevated:#1F2024; --bg-hover:#25262B;
--border:rgba(255,255,255,.07); --border-strong:rgba(255,255,255,.12);
--text:#ECECEE; --text-2:#A1A1AA; --text-3:#8A8D96;
--accent:#8B7CF6; --accent-soft:#B0A5FF; --accent-bg:rgba(139,124,246,.14); --focus:#B0A5FF;
--on:#3FB97A; --off:#F07872; --loading:#E5A23B; --error:#F07872;
--on-bg:rgba(63,185,122,.12); --error-bg:rgba(240,120,114,.12); --loading-bg:rgba(229,162,59,.12);
--font: "Inter Variable","Segoe UI Variable","Segoe UI",system-ui,sans-serif;
--mono: "Geist Mono","Cascadia Code",Consolas,monospace;
--r-chip:6px; --r-btn:10px; --r-card:14px; --r-composer:20px; --r-bubble:18px;
--s1:4px; --s2:8px; --s3:12px; --s4:16px; --s5:24px; --s6:32px;
--dur-fast:140ms; --dur-panel:200ms; --ease:cubic-bezier(.2,.8,.2,1);
```

Tipografía: UI 13px/20px; etiquetas de sección 11px/16px 500 color `--text-3`; chat 15px/24px;
títulos 20px/28px 600. Cifras con `font-variant-numeric: tabular-nums`. Sin sombras salvo menús y
modales (`0 8px 24px rgba(0,0,0,.4)`). Sin degradados, sin brillos, sin cristal.
Respetar `prefers-reduced-motion`. Foco visible: anillo 2px `--focus`.

### Estructura

- **Barra lateral izquierda (260px, plegable a 0 con Ctrl+B y botón):** logo "Local AI" + botón plegar;
  botón "Nuevo chat" (Ctrl+N); "Buscar" (Ctrl+K: modal que filtra chats por título y contenido);
  sección **Delegadas** con "En curso" (insignia lavanda con el número si >0) y "Completadas" (número gris);
  sección **Fijados**; sección **Recientes** agrupada en Hoy / Ayer / Últimos 7 días / Anteriores.
  Fila de chat: hover `--bg-hover`, activa `--bg-elevated`; al pasar el ratón aparece "⋯" con
  Fijar/Desfijar, Renombrar (edición en línea), Eliminar (confirmación). Abajo: botón Ajustes.
- **Cabecera del área principal (48px):** título del chat (clic para renombrar), a la derecha botón de
  fijar y botón **"Modelos"** con punto verde y número de modelos encendidos; abre/cierra el panel derecho (Ctrl+M).
- **Chat:** columna centrada máx. 720px. Mensaje del usuario: burbuja a la derecha, `--bg-elevated`,
  radio 18. Respuesta: sin caja, markdown (react-markdown + remark-gfm), bloques de código con fondo
  `--bg-sidebar`, borde, radio 10, botón copiar, resaltado de sintaxis sobrio. Razonamiento: bloque
  plegable "Pensamiento" en `--text-3`. Bajo cada respuesta, al pasar el ratón: modelo · tok/s · copiar ·
  regenerar. Cursor parpadeante durante el streaming. Autoscroll salvo si el usuario ha subido.
- **Chat vacío:** saludo centrado ("¿En qué trabajamos?", 28px) con el compositor centrado debajo.
- **Compositor:** máx. 720px, radio 20, `--bg-surface`, borde `--border-strong`. Textarea autoajustable
  (máx. 40% de la altura). Enter envía, Shift+Enter salto. Fila inferior: selector de modelo (desplegable
  con punto de estado; si eliges uno apagado ofrece "Encender") y botón circular lavanda de enviar, que
  pasa a "detener" (cuadrado) mientras genera. Si no hay modelos encendidos: aviso discreto
  "Enciende un modelo para empezar" con botón que abre el panel.
- **Panel derecho "Modelos" (320px, se desliza 200ms, se superpone o empuja al chat):** cabecera con cerrar,
  filtro si hay más de 6 modelos, tarjetas (radio 14, `--bg-surface`, borde): punto de estado
  (verde `--on` encendido, rojo `--off` apagado, ámbar `--loading` con pulso mientras carga, rojo + texto
  "Error" si falla), nombre, interruptor (lavanda cuando está encendido), subtítulo
  "Activo · 2,1 GB" / "Apagado · 20,6 GB" / "Cargando…" / "Error: …" / "Generando…" si busy.
  Chevron para desplegar ajustes: Contexto (4096/8192/16384/32768/65536), Capas GPU (número o vacío = auto),
  Args extra, botón "Ver log" (modal monoespaciado). Pie: "Recargar lista" y enlace a Ajustes.
- **Vista Delegadas:** sustituye al chat. Filtros Todas / En curso / Completadas / Fallidas. Lista de filas
  con borde (no tarjetas): estado (punto + texto), título, modelo, duración, hace cuánto. Clic despliega:
  prompt, resultado en markdown con copiar, error. Estado vacío: explica cómo conectar Claude y muestra
  `mcpCommand` con botón copiar.
- **Vista Ajustes:** ruta de llama-server (+ "Detectar"), carpetas de modelos (añadir con selector de
  carpeta, quitar), puerto base, API (puerto, token oculto con mostrar/regenerar, comando MCP con copiar).
- **Toasts** abajo a la derecha para errores y confirmaciones. Esc cierra modales y menús.
- Textos de la interfaz en español, frase en minúscula inicial ("Nuevo chat", no "Nuevo Chat").

---

## 8. Lanzadores del usuario (v1.1) — los modelos se arrancan tal cual los tiene el usuario

El usuario ya tiene scripts `.cmd` junto a sus modelos. Ejemplos reales:

```
rem %USERPROFILE%\modelos\Mini-chat.cmd
start "" http://localhost:8080
"%~dp0llama-cuda\llama-server.exe" -m "%~dp0Mini-3B-Q4_K_M.gguf" -ngl 99 -fa on -c 16384 -ctk q8_0 -ctv q8_0 -np 1 --jinja --port 8080

rem %USERPROFILE%\models\Modelo-35B-Plus\Iniciar Modelo Plus.cmd
"%LOCALAPPDATA%\llama.cpp\b13059\llama-server.exe" ^
  -m "%~dp0Modelo-35B-Plus-IQ4_XS.gguf" ^
  --lora-scaled "%~dp0Modelo-35B-Plus-V2-DenseOnly.gguf:1.5" ^
  --lazy-mode auto -ngl 99 --cpu-moe --fit off ^
  -ot "token_embd\.weight=CPU" ^
  -t 6 -c 32768 -np 1 -ctk q8_0 -ctv q8_0 --flash-attn on ^
  --alias modelo-35b --host 127.0.0.1 --port 8080 ^
  --temp 0.7 --top-p 0.85 --top-k 20 --min-p 0.05
pause

rem %USERPROFILE%\models\Modelo-35B\Iniciar Modelo.cmd
"%LOCALAPPDATA%\llama.cpp\b13059\llama-server.exe" -m "%~dp0Modelo-35B-UD-Q4_K_M-00001-of-00002.gguf" --load-mode mmap --lazy-mode on -t 6 -c 32768 -np 1 --cache-ram 1024 --alias modelo-35b --host 127.0.0.1 --port 8080 --temp 1.0 --top-p 0.95 --top-k 20 --min-p 0.0
```

Regla: **si un modelo tiene lanzador, se arranca exactamente con ese ejecutable y esos argumentos**, cambiando
solo `--host`/`--port` (se quitan los del script y se añaden `--host 127.0.0.1 --port <puerto asignado>`).
No se añade `-c`, `-ngl` ni `--jinja`, y `ModelConfig` se ignora para ese modelo. Sin lanzador: comportamiento de §4.

### Tipos nuevos (añadir a ModelInfo)

```ts
interface Launcher {
  source: string;   // ruta absoluta del .cmd/.bat
  exe: string;      // ejecutable ya expandido
  args: string[];   // argumentos ya expandidos, tal cual el script (incluido -m), sin tocar
  port: number | null; // --port del script, si lo tiene
}
interface ModelInfo { /* …campos de §1… */ launcher: Launcher | null; external: boolean; }
```

`external = true` cuando el modelo está encendido por un proceso que no lanzó la app (ver abajo).

### Detección de lanzadores (backend)

- En cada carpeta de `modelDirs` (recursivo, máx. 4 niveles) leer los `*.cmd` y `*.bat`.
- Unir líneas que terminan en `^` (continuación de cmd). Quedarse con la línea cuyo primer token es un
  ejecutable que termina en `llama-server.exe` (con o sin comillas). Ignorar `rem`, `echo`, `title`, `start`, `pause`, `@echo off`.
- Expandir `%~dp0` (carpeta del script con barra final) y cualquier `%VAR%` de entorno (`LOCALAPPDATA`,
  `USERPROFILE`, `APPDATA`…). Trocear con reglas de comillas de Windows (comillas dobles agrupan; se quitan).
- Valor de `-m`/`--model` → ruta del modelo; normalizar (minúsculas, `\`) y asociar al `ModelInfo` con esa ruta.
- **Ocultar adaptadores:** cualquier `.gguf` que aparezca en un lanzador como valor de `--lora`, `--lora-scaled`
  (la parte antes de `:`), `--mmproj`/`-mm`, `--model-draft`/`-md` o `--control-vector*` no se lista como modelo.
  Además, no listar un `.gguf` cuya metadata GGUF tenga `general.type = "adapter"` (leer solo la cabecera
  y los pares clave-valor iniciales; si falla la lectura, listarlo).
- Si un modelo tiene varios lanzadores, usar el primero por orden alfabético de ruta.

### Modelos abiertos fuera de la app ("external")

- Al escanear y cada 5 s: para cada modelo con `launcher.port`, y que la app no haya lanzado, hacer
  `GET http://127.0.0.1:<port>/props` (timeout 700 ms). Si responde y su `model_path` normalizado coincide con el
  del modelo → `status "on"`, `port = launcher.port`, `external = true`. Si deja de responder → `"off"`, `external = false`.
- El chat y las delegadas funcionan igual contra ese puerto.
- `stop_model` de un modelo externo: localizar el PID que escucha en ese puerto (tabla TCP de Windows o
  `netstat -ano`), comprobar que el ejecutable se llama `llama-server.exe` y terminarlo.
- `start_model` de un modelo con lanzador cuyo puerto del script ya está ocupado por OTRO modelo: no pasa nada,
  la app usa su propio puerto (desde `basePort`, saltando los ocupados).

### Interfaz

- En la tarjeta del panel de modelos, si `launcher`: el desplegable de ajustes muestra en lugar del formulario
  "Se arranca con tu script" + nombre del `.cmd` + los argumentos en monoespaciada (solo lectura, seleccionable)
  y el botón "Ver log". Si `external`: chip pequeño "Abierto fuera de la app" (11px, `--text-3`, borde `--border`).

---

## 9. Razonamiento activable (v1.2)

El usuario quiere activar o desactivar el razonamiento ("thinking") por mensaje.

- `send_message` recibe un argumento nuevo opcional `thinking: boolean | null` (null = lo que haga el modelo por defecto).
- Backend: si `thinking` es `true` o `false`, añadir al cuerpo de `/v1/chat/completions`
  `"chat_template_kwargs": { "enable_thinking": <bool> }`. Además, si es `false`, añadir
  `"reasoning_budget": 0` (llama-server lo ignora si no lo soporta). Si es null, no añadir nada.
- `/api/delegate` acepta `thinking?: boolean` con la misma semántica (por defecto null).
- MCP `delegate_task` acepta `thinking?: boolean` y lo reenvía.
- `Chat` gana el campo opcional `thinking?: boolean | null` (preferencia guardada por chat; por defecto null).
- Interfaz: en la fila inferior del compositor, a la izquierda, un botón tipo píldora con icono `Brain`
  y texto "Razonar". Tres estados que rotan al hacer clic: auto (null, icono y texto `--text-3`, sin borde de color),
  activado (true, texto y icono `--accent-soft`, fondo `--accent-bg`), desactivado (false, icono `BrainCog`/tachado o
  texto "Sin razonar", `--text-3` con borde `--border-strong`). Tooltip explica el estado. Se guarda en el chat.

---

## 10. Esfuerzo de razonamiento y ajustes por chat (v1.3) — sustituye a §9 en la interfaz

### Capacidades por modelo (backend detecta, la interfaz solo pinta)

`ModelInfo` gana:
```ts
interface ReasoningInfo {
  toggle: boolean;      // la plantilla usa enable_thinking
  levels: string[];     // niveles de reasoning_effort que admite la plantilla, en orden de menor a mayor,
                        // SIN "off" (p. ej. ["low","high","xhigh"]); [] si no tiene
  default: string | null; // nivel que usa la plantilla cuando no se indica nada (p. ej. "high"), o "on" si solo tiene toggle
}
interface ModelInfo { /* … */ reasoning: ReasoningInfo | null; } // null = el modelo no razona
```
Detección leyendo `tokenizer.chat_template` del GGUF (reutilizar gguf.rs; leer KV hasta encontrar la clave,
saltando arrays y valores grandes):
- `toggle` = la plantilla contiene `enable_thinking`.
- `levels`: si contiene `reasoning_effort`, buscar la tupla de valores permitidos con una regex del estilo
  `reasoning_effort[^\n]*not in \(([^)]*)\)` y extraer las cadenas entre comillas; quitar "off" y ordenar por
  `["minimal","low","medium","high","xhigh","max"]` (desconocidos al final). Si no se encuentra la tupla → [].
- `default`: si la plantilla contiene `else 'X'` justo tras `reasoning_effort if reasoning_effort is not none` → X; si
  `toggle` y no hay niveles → "on"; si no → null.
- `reasoning = null` si ni `toggle` ni `levels`. Si un modelo tiene `<think>` pero no `enable_thinking`:
  `{ toggle:false, levels:[], default:"on" }` (razona siempre, no se puede apagar).
Cachear por ruta+tamaño+mtime para no releer en cada escaneo.

### Ajustes por chat
`Chat` gana (todos opcionales, `null` = usar lo que diga el modelo / el `.cmd`):
```ts
effort?: string | null;        // "off" | uno de levels | "on"
temperature?: number | null;   // 0–2
maxTokens?: number | null;     // longitud máxima de respuesta
```
(`systemPrompt` ya existe.) `thinking` (§9) queda obsoleto: al leer un chat antiguo con `thinking: false` → `effort: "off"`,
`true` → `effort: null`.

### Comando y petición
`send_message` sustituye `thinking` por `options: { effort: string|null, temperature: number|null, maxTokens: number|null }`.
Construcción del cuerpo (`apply_reasoning`), según el `ReasoningInfo` del modelo:
- `effort` null → no tocar nada.
- `"off"` → `chat_template_kwargs.enable_thinking = false`; si `levels` no está vacío y la plantilla admite "off",
  además `chat_template_kwargs.reasoning_effort = "off"`; `reasoning_budget = 0`.
- `"on"` → `enable_thinking = true`.
- un nivel de `levels` → `enable_thinking = true` (si `toggle`) y `reasoning_effort = <nivel>`.
- valor no admitido por el modelo → ignorarlo (no enviar nada).
- `temperature` → `"temperature"`; `maxTokens` → `"max_tokens"`.
`/api/delegate` acepta `effort?: string` (y sigue aceptando `thinking?: bool` mapeado como arriba) además de `maxTokens`, `temperature`.

### Interfaz (estilo menú de modelo de Claude)
- Se elimina el botón "Razonar" del compositor.
- Botón del selector (abajo a la derecha del compositor): punto de estado + nombre del modelo + si el modelo razona,
  texto `--text-3` con el esfuerzo actual ("Alto", "Sin razonar", "Razonar"…) + chevron.
- Menú (se abre hacia arriba, ancho 300, `--bg-elevated`, borde `--border-strong`, radio 12, padding 4, sombra de menú):
  1. Lista de modelos: fila 36px, punto de estado, nombre (elipsis), a la derecha ✓ si es el elegido o botón pequeño
     "Encender" si está apagado. Atajos 1–9 para elegir modelo mientras el menú está abierto.
  2. Separador 1px `--border`.
  3. Fila "Esfuerzo" con el valor actual a la derecha en `--text-3` y chevron ›; solo si el modelo elegido tiene `reasoning`.
     Al pasar el ratón o hacer clic abre un SUBMENÚ a la derecha (o a la izquierda si no cabe), ancho 300, mismo estilo:
     - Texto 12px `--text-3` arriba: "Más esfuerzo da respuestas más elaboradas, pero tarda más y gasta más tokens."
     - Opciones con ✓ lavanda en la elegida: "Sin razonar" (off, solo si `toggle` o "off" admitido),
       después cada nivel traducido (minimal→Mínimo, low→Bajo, medium→Medio, high→Alto, xhigh→Extra, max→Máximo),
       y si no hay niveles pero sí toggle, "Razonar" (on). La opción igual a `default` lleva chip "Recomendado"
       (11px, fondo `--bg-hover`, radio 6, padding 0 6px). Si `effort` del chat es null, se marca con ✓ la opción `default`.
  4. Fila "Ajustes del chat…" (icono SlidersHorizontal) → abre un Modal "Ajustes del chat" con:
     instrucciones de sistema (textarea 6 filas), temperatura (slider 0–2 paso 0.05 + valor + botón "Por defecto" que la pone a null),
     longitud máxima (número, vacío = sin límite). Guardar → actualiza el chat (save_chat si existe) y el estado.
- El estado del compositor sigue al chat activo; un chat nuevo hereda el último esfuerzo elegido para ese modelo
  (guardar en localStorage `myai.effort.<modelId>`, con try/catch).
- Delegadas: sin cambios de interfaz.

---

## 11. Indicador de contexto, fila de modelo estilo Claude y nombres cortos (v1.4)

### Backend
- `ModelInfo.ctxSize: number | null`: tamaño real de contexto del servidor. Cuando un modelo pasa a "on" (propio o
  externo), hacer `GET /props` y leer `default_generation_settings.n_ctx` (o `n_ctx` en la raíz si no existe).
  Si el servidor usa varios slots, dividir no: usar ese valor tal cual. null si apagado o si falla.
- Estadísticas de cada respuesta (`chat://done.stats` y `Message.stats`): añadir `contextTokens: number` =
  `timings.cache_n + timings.prompt_n + timings.predicted_n` del último chunk; si no hay `timings`, usar
  `usage.total_tokens`; si tampoco, omitir el campo. Pedir `"stream_options": {"include_usage": true}` en el stream.
- Delegadas: guardar `contextTokens` también en `Delegation` (opcional, sin interfaz nueva).

### Interfaz
- **Nombre corto** (`src/lib/modelName.ts`, función `shortModelName(name)`): partir por `-`/`_`; quitar tokens de
  cuantización y formato (que empiecen por `Q` o `IQ` seguidos de dígito, `UD`, `K`, `M`, `S`, `L`, `XS`, `XL`, `F16`,
  `BF16`, `F32`, `GGUF`) y el tag MoE `A<n>B`; quitar sufijos de partes `0000N-of-0000M`; unir con espacios.
  Ejemplos: `Modelo-35B-UD-Q4_K_M` → `Modelo 35B`; `Modelo-35B-Plus-IQ4_XS` → `Modelo 35B Plus`;
  `Mini-3B-Q4_K_M` → `Mini 3B`. El nombre completo sigue en tooltips y en el panel de modelos.
  Usar el nombre corto en el selector, el menú de modelos, la fila de metadatos de cada respuesta y las delegadas.
- **Fila bajo el compositor** (como Claude): el selector de modelo SALE de dentro de la caja del compositor.
  Debajo de la caja, alineada a la derecha con el borde de la caja, una fila de 28px con:
  1. botón texto: nombre corto del modelo (13px `--text`, 500) + nivel de esfuerzo (13px `--text-3`, p. ej. "Alto",
     "Sin razonar"; nada si el modelo no razona). Sin chevron, sin borde; hover fondo `--bg-hover`, radio 8, padding 0 8px.
     Al pulsar abre el mismo menú de modelos/esfuerzo/ajustes (ModelMenu) hacia arriba, alineado a la derecha.
     Si no hay modelo encendido: "Elige un modelo" en `--text-3`.
  2. el **anillo de contexto**: SVG 16×16, círculo de fondo `--border-strong` 2px y arco de progreso 2px con
     `stroke-linecap: round`, empezando arriba. Porcentaje = contextTokens del último mensaje del asistente del chat
     activo / ctxSize del modelo seleccionado. Color del arco: <60 % `--on`, 60–85 % `--loading`, >85 % `--error`.
     Sin datos (chat nuevo, modelo apagado o sin ctxSize): solo el círculo de fondo. Transición de 300ms.
     Al pasar el ratón: tooltip propio (no `title`), arriba, `--bg-elevated`, borde, radio 8, 12px:
     "Contexto: 38 %" en una línea y "12.340 de 32.768 tokens" en `--text-3` debajo (es-ES); sin datos: "Contexto: sin datos todavía".
     Si supera 85 % añadir una línea `--error`: "Casi lleno: empieza un chat nuevo pronto".
- No hay selector de modo "Automático".

---

## 12. Tamaño de contexto por modelo (v1.5)

El tamaño de contexto es un ajuste DEL MODELO (se aplica al arrancar llama-server con `-c`). Los `.cmd` del usuario no se modifican.

### Backend
- `ModelConfig` gana `ctxOverride: number | null` (por defecto null = usar lo que diga el script; para modelos sin script, `ctxSize` actual sigue valiendo). Persistido en `model-configs.json`; serde con `#[serde(default)]` para configs antiguas.
- `ModelInfo` gana:
  - `maxCtx: number | null`: contexto máximo del modelo, leído de la cabecera GGUF (clave que termina en `.context_length`, p. ej. `llama.context_length`), cacheado junto a `reasoning`. Para modelos divididos, primera parte.
  - `scriptCtx: number | null`: valor de `-c`/`--ctx-size`/`--ctx_size` (también `--ctx-size=N`) en los args del script, si lo hay.
- Al arrancar un modelo con launcher: si `config.ctxOverride` es Some(n), en los args del script REEMPLAZAR el valor de `-c`/`--ctx-size`/`--ctx_size` (y la forma `--ctx-size=N`) por n; si el script no lo tiene, añadir `-c n`. Si es None, no tocar nada. Para modelos sin launcher: `ctxOverride` si existe, si no `ctxSize`.
- Comando nuevo `set_model_ctx { id, ctx: number | null } -> ModelInfo`: valida `ctx` (múltiplo de 256, 512 ≤ ctx ≤ maxCtx si se conoce), guarda `ctxOverride`, emite models://changed. Si el modelo está "on"/"loading" y lo arrancó la app: parar y volver a arrancar (misma ruta que stop+start), devolviendo el ModelInfo en "loading". Si es externo (abierto fuera de la app) y está "on": parar el proceso externo (misma lógica de stop_model) y arrancarlo desde la app. Si está apagado: solo guardar.
- Tests: reemplazo de `-c 32768`, de `--ctx-size=8192`, añadido cuando no existe, `None` no cambia args, lectura de `scriptCtx`, validación de rangos, lectura de `context_length` de un GGUF sintético.

### Interfaz
- En ModelMenu, debajo de "Esfuerzo", fila "Contexto" (icono `Gauge`) con el valor efectivo a la derecha en `--text-3` ("32K") y chevron ›. Efectivo = `config.ctxOverride ?? scriptCtx ?? config.ctxSize` (modelos sin script: `config.ctxSize`).
  Submenú lateral (mismo estilo y comportamiento que el de Esfuerzo, ancho 300): texto 12px `--text-3`
  "Más contexto permite conversaciones más largas, pero usa más memoria y puede hacer el modelo más lento. Cambiarlo reinicia el modelo."
  Opciones: "Valor de tu script (32K)" (solo si `scriptCtx` != null; selecciona `null`), y 4K, 8K, 16K, 32K, 64K, 128K, 256K filtrando las que superen `maxCtx` (si `maxCtx` es null mostrar hasta 128K). ✓ lavanda en la efectiva. Las opciones ≥ 64K llevan un icono Info (14px, `--text-3`) con tooltip propio a la derecha (fondo `--bg-elevated`, borde, radio 8, 12px, ancho 260):
  "Usa mucha más memoria y puede hacer el modelo más lento. Con poca VRAM puede no llegar a cargar."
  Mostrar además bajo cada opción ≥ 32K, no: solo el icono.
- Al elegir una opción distinta de la efectiva: si el modelo está encendido, `window.confirm`-style Modal propio "¿Reiniciar {nombre corto}?" con texto "Se reiniciará con {N} de contexto. Las respuestas en curso se cortarán." y botones "Cancelar" / "Reiniciar" (acento); si está apagado, aplicar directo con toast "Contexto de {nombre corto}: {N}". Llama a `set_model_ctx`.
- El anillo de contexto usa `ctxSize` real del servidor (ya existe) así que se actualiza solo al terminar de cargar.
- Mock: `maxCtx` 131072 para los Modelo y 262144 para Mini, `scriptCtx` 32768/16384, `setModelCtx` actualiza el mock y simula el reinicio (loading → on a los 2 s).

### 12.1 Contexto recomendado y memoria estimada (v1.5.1)

Backend:
- `ModelInfo.kvBytesPerToken: number | null`: bytes de caché KV por token de contexto, estimados desde la cabecera GGUF
  (misma lectura/caché que `maxCtx`): `block_count` × `attention.head_count_kv` × (`attention.key_length` + `attention.value_length`) × bytes del tipo de caché.
  Claves con prefijo de arquitectura (`<arch>.`; leer `general.architecture`). Si `key_length`/`value_length` faltan:
  `embedding_length / head_count` para ambos. Si `head_count_kv` es un array, sumar los valores distintos de cero (capas con atención).
  Si existe `<arch>.full_attention_interval` (o similar), contar solo `block_count / intervalo` capas. Bytes por elemento según los args del script
  (`-ctk`/`--cache-type-k` y `-ctv`/`--cache-type-v`; por defecto f16): f32=4, f16=bf16=2, q8_0=34/32, q5_1=24/16... usar: q8_0=1.0625, q5_1=0.75, q5_0=0.6875, q4_1=0.625, q4_0=0.5625.
  Si no se puede determinar algo → null. Tests con un GGUF sintético y los tipos de caché.
Interfaz:
- En el submenú Contexto, cada opción muestra a la derecha, antes del ✓/ⓘ, la memoria estimada de caché: `kvBytesPerToken * ctx`
  en GB con 1 decimal (es-ES) o MB si < 1 GB, en 12px `--text-3` tabular-nums ("≈ 1,3 GB"). Si `kvBytesPerToken` es null no se muestra.
- Chip "Recomendado" (mismo estilo que el de Esfuerzo) en UNA opción: la del valor del script (`scriptCtx`) si existe; si no, 16K (o la mayor opción
  disponible ≤ 16K). La opción "Valor de tu script (32K)" y la opción numérica igual comparten el ✓ pero el chip va solo en la fila "Valor de tu script"
  cuando existe esa fila; si el script no existe, en la numérica.
- El texto introductorio del submenú añade una segunda línea 12px `--text-3`: "Lo recomendado es el valor de tu script, ajustado a tu equipo." (o "Un buen punto de partida para tu equipo." si no hay script).

---

## 13. Adjuntos (texto, código, PDF) e imágenes con visión (v1.6)

### Tipos
```ts
type AttachmentKind = "text" | "pdf" | "image";
interface Attachment {
  id: string;            // uuid
  kind: AttachmentKind;
  name: string;
  mime: string;
  sizeBytes: number;
  text?: string;         // text: contenido (truncado a 200 000 caracteres); pdf: texto extraído
  pages?: number;        // pdf: número de páginas
  scanned?: boolean;     // pdf sin texto útil
  imagePath?: string;    // image: ruta absoluta de la copia guardada por el backend
  width?: number; height?: number; // image
  truncated?: boolean;
}
interface Message { /* … */ attachments?: Attachment[]; }   // content = lo que escribió el usuario, sin los adjuntos
interface VisionInfo { available: boolean; mmprojPath: string | null; fromScript: boolean; active: boolean; }
interface ModelInfo { /* … */ vision: VisionInfo; }          // active = /props.modalities.vision === true con el modelo encendido
interface ModelConfig { /* … */ visionEnabled: boolean; }    // por defecto false
```

### Backend
- **Visión (mmproj):** al escanear, los `.gguf` con "mmproj" en el nombre siguen ocultos de la lista, pero se asocian a modelos:
  un mmproj de la MISMA carpeta (o subcarpetas) que el modelo; si hay varios, el de mayor prefijo común con el nombre del modelo
  (sin sufijos de cuantización), desempate alfabético; si solo hay uno en la carpeta, ese. También cuenta el valor de `--mmproj`/`-mm`
  de los args del script (`fromScript = true`: el script ya lo activa y no se puede apagar desde la app).
  `vision.available = mmprojPath.is_some()`. `vision.active` se actualiza cuando el modelo está "on" leyendo `/props`
  (`modalities.vision`), junto a ctxSize. Para modelos con launcher, con `config.visionEnabled` y sin `--mmproj` en el script: añadir
  `--mmproj <ruta>` a los args al arrancar (sin tocar el .cmd); para modelos sin launcher: igual.
- Comando `set_model_vision { id, enabled } -> ModelInfo`: guarda `visionEnabled` y, si el modelo está on/loading y lo gestiona la app
  (o es externo), lo reinicia exactamente igual que `set_model_ctx`. Error claro si `vision.available` es false o `fromScript` es true.
- **Adjuntos de imagen:** comando `save_attachment { chatId, name, dataBase64, mime } -> { path, width, height, sizeBytes }` que guarda en
  `<appData>/chats/<chatId>/attachments/<uuid>.<ext>` (ext por mime: png/jpg/webp/gif; rechazar otros; máx. 20 MB; leer width/height de la cabecera del archivo).
  Comando `read_attachment { path } -> string` (data URL base64) para miniaturas y vista ampliada; solo permite rutas dentro de `<appData>/chats/`.
  `delete_chat` borra también la carpeta de adjuntos del chat.
- **send_message:** `InputMessage` gana `images: Vec<String>` (rutas absolutas de adjuntos de imagen, `#[serde(default)]`). Para cada
  mensaje con imágenes, el cuerpo OpenAI lleva `content` como array: `[{"type":"text","text":…}, {"type":"image_url","image_url":{"url":"data:<mime>;base64,<…>"}}, …]`
  (leer y codificar los ficheros en el backend, validando que estén en `<appData>/chats/`). Si algún mensaje lleva imágenes y el modelo NO tiene
  `vision.active`, devolver error inmediato `"Este modelo no tiene la visión activada."` por chat://done (campo error) sin llamar al servidor.
- Persistencia: `Message.attachments` se guarda tal cual en el JSON del chat (campo `#[serde(default)]`, serde camelCase).
- Tests: asociación mmproj (misma carpeta, varios candidatos, desempate, ninguno), inyección/reemplazo de `--mmproj` en args, validación de rutas
  de `read_attachment`/`save_attachment`, construcción del `content` con imágenes, error sin visión activa.

### Interfaz
- **Adjuntar:** el botón `+` del compositor se activa: abre selector de archivos (`<input type="file" multiple>`; accept: txt, md, csv, json, xml, yaml,
  log, código habitual, pdf, png, jpg, jpeg, webp, gif) y también arrastrar y soltar sobre toda el área de chat con una capa
  "Suelta para adjuntar" (borde discontinuo `--accent`, fondo `--bg-base` al 85 %, radio 14) y pegar imágenes desde el portapapeles en el textarea.
  Máx. 10 adjuntos por mensaje; toast de error si se supera o el tipo no se admite.
- **Procesado en el cliente** (`src/lib/attachments.ts`):
  - texto/código: `File.text()`, máx. 1 MB, truncar a 200 000 caracteres (`truncated = true`).
  - PDF: `pdfjs-dist` (ya instalado; `import * as pdfjs from "pdfjs-dist"`, worker con `import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url"` y `pdfjs.GlobalWorkerOptions.workerSrc = workerUrl`):
    extraer texto de todas las páginas (separadas por `\n\n--- página N ---\n\n`); `pages`; si el texto medio es < 20 caracteres por página → `scanned = true`.
    Si `scanned` y el modelo elegido tiene `vision.active`: renderizar hasta 8 primeras páginas a canvas (ancho 1200px) y adjuntarlas como imágenes
    (kind "image", nombre `{pdf} · pág. N`); si no hay visión: aviso en el chip "PDF escaneado: sin texto que leer".
  - imágenes: cargar, reducir a máx. 1568px en el lado largo (canvas), codificar a PNG (o JPEG 0.9 si pesa > 4 MB), `save_attachment` en el chat
    (crear el chat si aún no existe), guardar `imagePath`, `width`, `height`.
- **Chips** sobre el textarea dentro de la caja del compositor: fila con scroll horizontal; chip 32px de alto (radio 10, `--bg-elevated`, borde `--border`):
  miniatura 24px (imagen) o icono (FileText/FileCode/FileImage) + nombre (elipsis, máx 160px) + tamaño/págs en `--text-3` + botón X. Chip de PDF escaneado
  con borde `--loading`. Mientras se procesa, chip con spinner.
- **Envío:** el contenido para el modelo se construye en el frontend: `typed + "\n\n" + adjuntos de texto/pdf`, cada adjunto como
  `"[Archivo: nombre]\n```\n<texto>\n```"`. Esto se aplica a TODOS los mensajes del historial con adjuntos, de modo que el contexto se mantiene.
  Las rutas de imágenes de cada mensaje van en `images`. El mensaje guardado conserva `content` (lo escrito) y `attachments`.
- **Burbuja de usuario:** debajo del texto, chips de adjuntos (no clicables para texto; los de imagen muestran miniatura 96px clicable → Modal con la imagen ampliada vía `read_attachment`).
- **Aviso de visión:** si hay imágenes adjuntas y el modelo no tiene `vision.active`: línea de aviso 12px bajo el compositor (`--error`): "Este modelo no puede ver imágenes."
  y, si `vision.available && !vision.fromScript`, un botón-enlace "Activar visión (reinicia el modelo)" → confirmación (mismo Modal que el reinicio por contexto) → `set_model_vision`.
  Enviar queda desactivado hasta resolverlo (o quitar las imágenes).
- **ModelMenu:** fila "Visión" (icono Eye) debajo de "Contexto": si `vision.available && !fromScript`, un Switch a la derecha con confirmación de reinicio al cambiar;
  si `fromScript`, texto `--text-3` "Activada por tu script"; si no `available`, fila atenuada con texto "Sin mmproj en la carpeta del modelo" y tooltip ⓘ "La visión necesita el archivo mmproj del modelo, en la misma carpeta."
- **ModelsPanel:** chip pequeño "Visión" (icono Eye 12px) en la línea de estado cuando `vision.active`.
- Mock: Modelo con `vision { available: true, mmprojPath: "…\\mmproj-Modelo-F16.gguf", fromScript: false, active: false }`, Mini sin visión; `saveAttachment`/`readAttachment` mock con data URLs en memoria; `setModelVision` simula reinicio.
