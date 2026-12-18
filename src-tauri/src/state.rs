use crate::{
    chat::Chat,
    delegations::{Delegation, DelegationStatus},
    models::{self, Configs, MetadataCache, ModelConfig, ModelInfo},
    process::{self, Generation, Run},
    storage::{self, ApiFile, Settings},
};
use std::{collections::HashMap, path::PathBuf, sync::Arc};
use tauri::{AppHandle, Emitter};
use tokio::{
    net::TcpListener,
    sync::{Mutex, RwLock},
};
use tokio_util::sync::CancellationToken;

pub struct ModelState {
    pub models: Vec<ModelInfo>,
    pub configs: Configs,
    pub runs: HashMap<String, Run>,
    pub external_generations: HashMap<String, Generation>,
    pub closed: bool,
}

pub struct AppState {
    pub app: AppHandle,
    pub dir: PathBuf,
    pub client: reqwest::Client,
    pub settings: RwLock<Settings>,
    pub models: Mutex<ModelState>,
    metadata_cache: Arc<Mutex<MetadataCache>>,
    pub model_lifecycle: Mutex<()>,
    pub requests: Mutex<HashMap<String, CancellationToken>>,
    pub delegations: Mutex<Vec<Delegation>>,
    pub chats: Mutex<()>,
    pub preferences: Mutex<()>,
    pub api: RwLock<ApiFile>,
    pub api_shutdown: Mutex<CancellationToken>,
}

impl AppState {
    pub async fn load(app: AppHandle, dir: PathBuf) -> Result<(Arc<Self>, TcpListener), String> {
        storage::initialize(&dir).await?;
        let settings_path = dir.join("settings.json");
        let settings: Settings = match storage::read(&settings_path).await? {
            Some(settings) => settings,
            None => {
                let settings = Settings::initial().await;
                storage::write(&settings_path, &settings).await?;
                settings
            }
        };
        let configs: Configs = storage::read(&dir.join("model-configs.json"))
            .await?
            .unwrap_or_default();
        let metadata_cache = Arc::new(Mutex::new(MetadataCache::default()));
        let mut models =
            models::discover(settings.model_dirs.clone(), metadata_cache.clone()).await?;
        for model in &mut models {
            model.config = configs.get(&model.id).cloned().unwrap_or_default();
        }
        let api_path = dir.join("api.json");
        let mut api: ApiFile = storage::read(&api_path).await?.unwrap_or_else(|| ApiFile {
            port: settings.api_port,
            token: storage::new_token(),
        });
        let listener = crate::api::bind(settings.api_port).await?;
        api.port = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        storage::write_api(&dir, &api).await?;

        let delegations_path = dir.join("delegations.json");
        let mut delegations: Vec<Delegation> =
            storage::read(&delegations_path).await?.unwrap_or_default();
        let mut changed = delegations.len() > 500;
        delegations.truncate(500);
        for delegation in &mut delegations {
            if matches!(
                delegation.status,
                DelegationStatus::Queued | DelegationStatus::Running
            ) {
                delegation.status = DelegationStatus::Failed;
                delegation.finished_at = Some(storage::now());
                delegation.error = Some("La aplicación se cerró durante la delegación.".into());
                changed = true;
            }
        }
        if changed {
            storage::write(&delegations_path, &delegations).await?;
        }

        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(5))
            .build()
            .map_err(|error| error.to_string())?;
        Ok((
            Arc::new(Self {
                app,
                dir,
                client,
                settings: RwLock::new(settings),
                models: Mutex::new(ModelState {
                    models,
                    configs,
                    runs: HashMap::new(),
                    external_generations: HashMap::new(),
                    closed: false,
                }),
                metadata_cache,
                model_lifecycle: Mutex::default(),
                requests: Mutex::default(),
                delegations: Mutex::new(delegations),
                chats: Mutex::default(),
                preferences: Mutex::default(),
                api: RwLock::new(api),
                api_shutdown: Mutex::default(),
            }),
            listener,
        ))
    }

    pub fn emit_models(&self, data: &ModelState) {
        let _ = self.app.emit("models://changed", &data.models);
    }

    pub async fn save_model_config(
        &self,
        data: &mut ModelState,
        index: usize,
        config: ModelConfig,
    ) -> Result<ModelInfo, String> {
        let mut configs = data.configs.clone();
        configs.insert(data.models[index].id.clone(), config.clone());
        storage::write(&self.dir.join("model-configs.json"), &configs).await?;
        data.configs = configs;
        data.models[index].config = config;
        self.emit_models(data);
        Ok(data.models[index].clone())
    }

    pub async fn rescan(&self, dirs: Vec<String>) -> Result<Vec<ModelInfo>, String> {
        let mut discovered = models::discover(dirs, self.metadata_cache.clone()).await?;
        let mut data = self.models.lock().await;
        for model in &mut discovered {
            model.config = data.configs.get(&model.id).cloned().unwrap_or_default();
            if let Some(old) = data.models.iter().find(|old| old.id == model.id)
                && (!old.external
                    || old.port == model.launcher.as_ref().and_then(|launcher| launcher.port))
            {
                model.status = old.status;
                model.port = old.port;
                model.ctx_size = old.ctx_size;
                model.vision.active = old.vision.active;
                model.busy = old.busy;
                model.external = old.external;
                model.error.clone_from(&old.error);
            }
        }
        for old in &data.models {
            if data.runs.contains_key(&old.id) && !discovered.iter().any(|model| model.id == old.id)
            {
                discovered.push(old.clone());
            }
        }
        models::sort_models(&mut discovered);
        data.external_generations.retain(|id, generation| {
            let retained = discovered
                .iter()
                .any(|model| model.external && &model.id == id);
            if !retained {
                generation.lifetime.cancel();
            }
            retained
        });
        let previous = std::mem::replace(&mut data.models, discovered);
        if !data.closed {
            process::refresh_external(self, &mut data).await;
        }
        if data.models != previous {
            self.emit_models(&data);
        }
        Ok(data.models.clone())
    }

    pub fn chat_path(&self, id: &str) -> Result<PathBuf, String> {
        if id.is_empty()
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err("ID de chat inválido.".into());
        }
        Ok(self.dir.join("chats").join(format!("{id}.json")))
    }

    pub async fn read_chat(&self, id: &str) -> Result<Chat, String> {
        let mut chat: Chat = storage::read(&self.chat_path(id)?)
            .await?
            .ok_or("Chat desconocido.")?;
        chat.migrate_thinking();
        Ok(chat)
    }

    pub async fn shutdown(&self) {
        let _preferences = self.preferences.lock().await;
        {
            let mut data = self.models.lock().await;
            data.closed = true;
            for run in data.runs.values_mut() {
                run.stop.cancel();
                run.generation.lifetime.cancel();
                drop(run.job.take());
            }
            for generation in data.external_generations.values() {
                generation.lifetime.cancel();
            }
        }
        self.api_shutdown.lock().await.cancel();
        for token in self.requests.lock().await.values() {
            token.cancel();
        }
    }

    pub async fn begin_generation(
        &self,
        id: &str,
    ) -> Result<(ModelInfo, uuid::Uuid, CancellationToken), String> {
        let mut data = self.models.lock().await;
        let index = process::model_index(&data, id).ok_or("Modelo desconocido.")?;
        if data.closed || data.models[index].status != models::ModelStatus::On {
            return Err("El modelo no está encendido.".into());
        }
        let generation = if data.models[index].external {
            data.external_generations.get_mut(id)
        } else {
            data.runs
                .get_mut(id)
                .filter(|run| !run.stop.is_cancelled())
                .map(|run| &mut run.generation)
        }
        .ok_or("El modelo se está apagando.")?;
        generation.count += 1;
        let instance = generation.instance;
        let lifetime = generation.lifetime.clone();
        if !data.models[index].busy {
            data.models[index].busy = true;
            self.emit_models(&data);
        }
        Ok((data.models[index].clone(), instance, lifetime))
    }

    pub async fn end_generation(&self, id: &str, instance: uuid::Uuid) {
        let mut data = self.models.lock().await;
        let generation = if let Some(run) = data.runs.get_mut(id) {
            Some(&mut run.generation)
        } else {
            data.external_generations.get_mut(id)
        };
        let Some(generation) = generation.filter(|generation| generation.instance == instance)
        else {
            return;
        };
        generation.count -= 1;
        if generation.count == 0
            && let Some(index) = process::model_index(&data, id)
        {
            data.models[index].busy = false;
            self.emit_models(&data);
        }
    }
}
