# parametric.

App de escritorio para Windows: chatear con modelos GGUF locales mediante `llama-server` (llama.cpp) y que Claude les delegue tareas por MCP. La desarrollan dos personas, cada una con su Claude. Responde en español sencillo.

## Dónde está cada cosa

- `src/`: interfaz (React 19 + TypeScript + Vite). Colores y fuentes en `src/styles/tokens.css`.
- `src-tauri/src/`: backend en Rust (Tauri 2): procesos de modelos, chat, adjuntos, delegadas, API local.
- `mcp-server/`: servidor MCP en Node que usa Claude para delegar.
- `SPEC.md`: contrato entre interfaz, Rust y MCP. Si cambias un comando, evento o tipo, actualízalo. `UI-CONTRACT.md` y `CLEANUP.md` son notas de la construcción inicial.

## Preparar el PC

Hace falta Node 20+, Rust, las herramientas de C++ de Visual Studio y WebView2. Para usar modelos, `llama-server`.

    npm ci
    cd mcp-server && npm ci && npm run build

Si la compilación falla con `LNK1104` (ruta demasiado larga), crea `src-tauri/.cargo/config.toml` con `[build]` y `target-dir = "C:/ruta/corta"`. Ese archivo no se sube.

## Probar

- `npm run dev`: interfaz en el navegador (puerto 1420) con datos de ejemplo de `src/lib/mock.ts`; no necesita modelos.
- `npm run tauri dev`: la app real.
- `npm run build` y `cargo test` (en `src-tauri/`): pásalos antes de subir nada.
- Instalador, solo si te lo piden: `npm run tauri build -- --bundles nsis`.

## Subir cambios

1. `git pull` antes de empezar.
2. Trabaja en una rama (`git switch -c nombre-del-cambio`), no directamente en `master`.
3. Sube la rama y abre un pull request. No uses `git push --force` sobre `master`.

## No cambiar sin hablarlo

- El identificador `com.sergi.localai`, la carpeta `.myai`, el nombre MCP `myai` y las claves `myai.*` de localStorage. Son nombres antiguos que se mantienen para no perder chats ni romper las delegadas.

## No subir nunca

Modelos `.gguf`, instaladores, `api.json` (lleva el token), chats, ni rutas o datos personales del PC.
