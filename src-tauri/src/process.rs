use crate::{
    launchers::{apply_mmproj, normalize_path},
    models::{ModelConfig, ModelInfo, ModelStatus, validate_ctx},
    state::{AppState, ModelState},
};
use serde_json::Value;
use std::{
    collections::{HashSet, VecDeque},
    io,
    path::PathBuf,
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{
    fs::{self, File, OpenOptions},
    io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader},
    process::{Child, Command},
    sync::Mutex,
    time::{self, MissedTickBehavior},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const LOG_LINES: usize = 300;
const POLL: Duration = Duration::from_millis(500);
const LOAD_TIMEOUT: Duration = Duration::from_secs(600);

pub struct Run {
    pub stop: CancellationToken,
    pub generation: Generation,
    status: tokio::sync::watch::Sender<ModelInfo>,
    pub job: Option<Job>,
    log: Arc<Mutex<Log>>,
}

pub struct Generation {
    pub instance: Uuid,
    pub lifetime: CancellationToken,
    pub count: usize,
}

impl Generation {
    fn new() -> Self {
        Self {
            instance: Uuid::new_v4(),
            lifetime: CancellationToken::new(),
            count: 0,
        }
    }
}

#[derive(Default)]
struct Log {
    lines: VecDeque<String>,
    file: Option<File>,
}

impl Log {
    fn push(&mut self, line: String) {
        if self.lines.len() == LOG_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }

    fn text(&self) -> String {
        self.lines
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn last_error(&self) -> Option<String> {
        let mut lines = self
            .lines
            .iter()
            .rev()
            .filter(|line| !line.trim().is_empty());
        let last = lines.next()?;
        if last.to_lowercase().contains("error") {
            return Some(last.clone());
        }
        Some(
            lines
                .find(|line| line.to_lowercase().contains("error"))
                .unwrap_or(last)
                .clone(),
        )
    }
}

fn background_command(path: &str) -> Command {
    let mut command = Command::new(path);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    command
}

pub async fn detect_llama_server() -> Option<String> {
    let output = background_command("where.exe")
        .arg("llama-server")
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
}

pub fn model_index(data: &ModelState, id: &str) -> Option<usize> {
    data.models.iter().position(|model| model.id == id)
}

#[derive(Debug)]
pub enum ModelError {
    Unknown,
    Operation(String),
}

impl ModelError {
    pub fn message(self) -> String {
        match self {
            Self::Unknown => "Modelo desconocido.".into(),
            Self::Operation(message) => message,
        }
    }
}

pub async fn start(state: &Arc<AppState>, id: &str) -> Result<ModelInfo, ModelError> {
    let _lifecycle = state.model_lifecycle.lock().await;
    start_model(state, id).await
}

async fn start_model(state: &Arc<AppState>, id: &str) -> Result<ModelInfo, ModelError> {
    let settings = state.settings.read().await.clone();
    let mut data = state.models.lock().await;
    let index = model_index(&data, id).ok_or(ModelError::Unknown)?;
    if data.closed {
        return Err(ModelError::Operation(
            "La aplicación se está cerrando.".into(),
        ));
    }
    if data.models[index].status.active() {
        return Ok(data.models[index].clone());
    }

    // Puertos ya usados por modelos de la app o por servidores externos detectados.
    // Se calcula antes del bucle para no retener `data` (que no es Sync) a través de un await.
    let reserved: std::collections::HashSet<u16> = data
        .models
        .iter()
        .filter_map(|model| model.port)
        .collect();
    let mut port = None;
    for candidate in settings.base_port..=u16::MAX {
        if reserved.contains(&candidate) {
            continue;
        }
        if let Ok(listener) = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, candidate))
            && let Ok(address) = listener.local_addr()
            && !reserved.contains(&address.port())
        {
            port = Some(address.port());
            break;
        }
    }
    let port =
        port.ok_or_else(|| ModelError::Operation("No hay ningún puerto disponible.".into()))?;

    let model = &mut data.models[index];
    model.status = ModelStatus::Loading;
    model.port = Some(port);
    model.ctx_size = None;
    model.vision.active = false;
    model.error = None;
    let model = model.clone();
    let stop = CancellationToken::new();
    let log = Arc::new(Mutex::new(Log::default()));
    data.runs.insert(
        id.into(),
        Run {
            stop: stop.clone(),
            generation: Generation::new(),
            status: tokio::sync::watch::channel(model.clone()).0,
            job: None,
            log: log.clone(),
        },
    );
    state.emit_models(&data);
    let task_state = state.clone();
    let task_model = model.clone();
    tauri::async_runtime::spawn(async move {
        supervise(
            task_state,
            task_model,
            settings.llama_server_path,
            port,
            stop,
            log,
        )
        .await;
    });
    Ok(model)
}

async fn capture(reader: impl AsyncRead + Unpin, log: Arc<Mutex<Log>>) {
    let mut reader = BufReader::new(reader);
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        match reader.read_until(b'\n', &mut bytes).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let line = String::from_utf8_lossy(&bytes)
                    .trim_end_matches(['\r', '\n'])
                    .to_owned();
                let mut log = log.lock().await;
                log.push(line);
                if bytes.last() != Some(&b'\n') {
                    bytes.push(b'\n');
                }
                if let Some(file) = &mut log.file
                    && let Err(error) = file.write_all(&bytes).await
                {
                    eprintln!("No se pudo escribir el log: {error}");
                    log.file = None;
                }
            }
        }
    }
}

fn launch(path: &str, model: &ModelInfo, port: u16) -> Result<(Child, Job), String> {
    let port = port.to_string();
    let binding = ["--host", "127.0.0.1", "--port", &port];
    let mmproj = (model.config.vision_enabled && !model.vision.from_script)
        .then_some(model.vision.mmproj_path.as_deref())
        .flatten();
    let mut command = if let Some(launcher) = &model.launcher {
        let exe = launcher.folder().join(&launcher.exe);
        let mut command =
            if std::path::Path::new(&launcher.exe).components().count() > 1 || exe.is_file() {
                background_command(&crate::models::display_path(&exe))
            } else {
                background_command(&launcher.exe)
            };
        command
            .current_dir(launcher.folder())
            .args(apply_mmproj(launcher.launch_args(model.config.ctx_override), mmproj))
            .args(binding);
        command
    } else {
        let extra =
            shell_words::split(&model.config.extra_args).map_err(|error| error.to_string())?;
        let ctx = model.config.ctx_override.unwrap_or(model.config.ctx_size);
        let mut command = background_command(path);
        command
            .args(["-m", &model.path])
            .args(binding)
            .args(["-c", &ctx.to_string()]);
        if let Some(layers) = model.config.gpu_layers {
            command.args(["-ngl", &layers.to_string()]);
        }
        command.arg("--jinja").args(apply_mmproj(extra, mmproj));
        command
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let job = Job::new().map_err(|error| error.to_string())?;
    let child = command.spawn().map_err(|error| error.to_string())?;
    job.assign(&child).map_err(|error| error.to_string())?;
    Ok((child, job))
}

async fn supervise(
    state: Arc<AppState>,
    model: ModelInfo,
    path: String,
    port: u16,
    stop: CancellationToken,
    log: Arc<Mutex<Log>>,
) {
    let id = &model.id;
    let log_path = log_path(&state, id);
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(log_path)
        .await;
    let child = match file {
        Ok(file) => {
            log.lock().await.file = Some(file);
            let mut data = state.models.lock().await;
            if stop.is_cancelled() {
                Err("Carga cancelada.".into())
            } else {
                launch(&path, &model, port).map(|(child, job)| {
                    data.runs.get_mut(id).expect("reserved model run").job = Some(job);
                    child
                })
            }
        }
        Err(error) => Err(format!("No se pudo abrir el log: {error}")),
    };

    let error = match child {
        Err(error) => error,
        Ok(mut child) => {
            let stdout = tokio::spawn(capture(
                child.stdout.take().expect("piped stdout"),
                log.clone(),
            ));
            let stderr = tokio::spawn(capture(
                child.stderr.take().expect("piped stderr"),
                log.clone(),
            ));
            let (mut error, use_log) = monitor(&state, id, port, &stop, &mut child).await;
            if let Some(run) = state.models.lock().await.runs.get_mut(id) {
                run.generation.lifetime.cancel();
                drop(run.job.take());
            }
            let _ = child.kill().await;
            let _ = stdout.await;
            let _ = stderr.await;
            let mut log = log.lock().await;
            if let Some(mut file) = log.file.take()
                && let Err(error) = file.flush().await
            {
                eprintln!("No se pudo cerrar el log: {error}");
            }
            if use_log && let Some(line) = log.last_error() {
                error = line;
            }
            error
        }
    };

    let mut data = state.models.lock().await;
    let run = data.runs.remove(id);
    if let Some(index) = model_index(&data, id) {
        let model = &mut data.models[index];
        let stopped = stop.is_cancelled();
        model.status = if stopped {
            ModelStatus::Off
        } else {
            ModelStatus::Error
        };
        model.port = None;
        model.ctx_size = None;
        model.vision.active = false;
        model.busy = false;
        model.error = (!stopped).then_some(error);
        if let Some(run) = run {
            run.status.send_replace(model.clone());
        }
        state.emit_models(&data);
    }
}

async fn monitor(
    state: &AppState,
    id: &str,
    port: u16,
    stop: &CancellationToken,
    child: &mut Child,
) -> (String, bool) {
    let url = format!("http://127.0.0.1:{port}/health");
    let health = async {
        let mut interval = time::interval(POLL);
        interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            if state
                .client
                .get(&url)
                .timeout(POLL)
                .send()
                .await
                .is_ok_and(|response| response.status() == reqwest::StatusCode::OK)
            {
                return;
            }
        }
    };

    tokio::select! {
        biased;
        () = stop.cancelled() => return (String::new(), false),
        result = child.wait() => return (exit_message(result), true),
        result = time::timeout(LOAD_TIMEOUT, health) => {
            if result.is_err() { return ("El modelo no respondió en 10 minutos.".into(), false); }
        }
    }

    let props = tokio::select! {
        biased;
        () = stop.cancelled() => return (String::new(), false),
        result = child.wait() => return (exit_message(result), true),
        props = server_props(&state.client, port) => props,
    };
    {
        let mut data = state.models.lock().await;
        if !stop.is_cancelled()
            && let Some(index) = model_index(&data, id)
        {
            let model = &mut data.models[index];
            model.status = ModelStatus::On;
            model.ctx_size = props.as_ref().and_then(props_ctx_size);
            model.vision.active = props.as_ref().is_some_and(props_vision);
            if let Some(run) = data.runs.get(id) {
                run.status.send_replace(data.models[index].clone());
            }
            state.emit_models(&data);
        }
    }

    tokio::select! {
        biased;
        () = stop.cancelled() => (String::new(), false),
        result = child.wait() => (exit_message(result), true),
    }
}

fn exit_message(result: io::Result<std::process::ExitStatus>) -> String {
    match result {
        Ok(status) => format!("llama-server terminó ({status})."),
        Err(error) => error.to_string(),
    }
}

async fn server_props(client: &reqwest::Client, port: u16) -> Option<Value> {
    client
        .get(format!("http://127.0.0.1:{port}/props"))
        .timeout(Duration::from_secs(2))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .await
        .ok()
}

fn props_ctx_size(props: &Value) -> Option<u64> {
    props["default_generation_settings"]["n_ctx"]
        .as_u64()
        .or_else(|| props["n_ctx"].as_u64())
}

fn props_vision(props: &Value) -> bool {
    props["modalities"]["vision"].as_bool() == Some(true)
}

fn matches_model_path(model: &ModelInfo, path: &str) -> bool {
    normalize_path(path) == normalize_path(&model.path)
}

pub fn clear_external(data: &mut ModelState, index: usize) {
    let model = &mut data.models[index];
    if let Some(generation) = data.external_generations.remove(&model.id) {
        generation.lifetime.cancel();
    }
    model.status = ModelStatus::Off;
    model.port = None;
    model.ctx_size = None;
    model.vision.active = false;
    model.external = false;
    model.busy = false;
    model.error = None;
}

pub async fn refresh_external(state: &AppState, data: &mut ModelState) -> bool {
    let owned_ports: HashSet<_> = data
        .models
        .iter()
        .filter(|model| data.runs.contains_key(&model.id))
        .filter_map(|model| model.port)
        .collect();
    let ports: HashSet<_> = data
        .models
        .iter()
        .filter(|model| !data.runs.contains_key(&model.id))
        .filter_map(|model| model.launcher.as_ref()?.port)
        .filter(|port| !owned_ports.contains(port))
        .collect();
    let props_by_port = futures_util::future::join_all(
        ports
            .into_iter()
            .map(|port| async move { (port, server_props(&state.client, port).await) }),
    )
    .await;
    let props_by_port: std::collections::HashMap<_, _> = props_by_port.into_iter().collect();

    let mut changed = false;
    for index in 0..data.models.len() {
        let model = &mut data.models[index];
        if data.runs.contains_key(&model.id) {
            continue;
        }
        let found = model
            .launcher
            .as_ref()
            .and_then(|launcher| launcher.port)
            .and_then(|port| {
                let props = props_by_port.get(&port)?.as_ref()?;
                let path = props["model_path"].as_str()?;
                matches_model_path(model, path)
                    .then_some((port, props_ctx_size(props), props_vision(props)))
            });
        if let Some((port, ctx_size, vision_active)) = found {
            if !model.external {
                data.external_generations
                    .insert(model.id.clone(), Generation::new());
                model.status = ModelStatus::On;
                model.port = Some(port);
                model.external = true;
                model.error = None;
                changed = true;
            }
            if model.ctx_size != ctx_size || model.vision.active != vision_active {
                model.ctx_size = ctx_size;
                model.vision.active = vision_active;
                changed = true;
            }
        } else if model.external {
            clear_external(data, index);
            changed = true;
        }
    }
    changed
}

pub async fn watch_external(state: Arc<AppState>) {
    let mut interval = time::interval(Duration::from_secs(5));
    interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        let mut data = state.models.lock().await;
        if data.closed {
            break;
        }
        if refresh_external(&state, &mut data).await {
            state.emit_models(&data);
        }
    }
}

#[cfg(windows)]
async fn stop_external(state: &AppState, model: &ModelInfo, port: u16) -> Result<(), String> {
    if !server_props(&state.client, port)
        .await
        .is_some_and(|props| {
            props["model_path"]
                .as_str()
                .is_some_and(|path| matches_model_path(model, path))
        })
    {
        return Err("El puerto ya no corresponde a este modelo.".into());
    }
    tokio::task::spawn_blocking(move || terminate_llama(port))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(windows)]
fn listening_pid(port: u16) -> Result<u32, String> {
    use std::os::windows::process::CommandExt;
    let output = std::process::Command::new("netstat.exe")
        .creation_flags(0x0800_0000)
        .args(["-ano", "-p", "tcp"])
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!("netstat terminó con {}.", output.status));
    }
    let mut listeners = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let fields: Vec<_> = line.split_whitespace().collect();
        // A TCP listener has an unspecified remote endpoint in every Windows locale.
        if let ["TCP", local, "0.0.0.0:0", _, pid] = fields.as_slice()
            && let Ok(local) = local.parse::<std::net::SocketAddrV4>()
            && local.port() == port
            && (*local.ip() == std::net::Ipv4Addr::LOCALHOST || local.ip().is_unspecified())
            && let Ok(pid) = pid.parse::<u32>()
        {
            listeners.push((*local.ip(), pid));
        }
    }
    listeners.sort_unstable_by_key(|&(ip, _)| ip.is_unspecified());
    let Some(&(address, pid)) = listeners.first() else {
        return Err(format!(
            "No se encontró un proceso escuchando en el puerto {port}."
        ));
    };
    if listeners
        .iter()
        .any(|&(ip, other)| ip == address && other != pid)
    {
        return Err(format!(
            "Hay varios procesos escuchando en el puerto {port}."
        ));
    }
    Ok(pid)
}

#[cfg(windows)]
fn terminate_llama(port: u16) -> Result<(), String> {
    use windows::{
        Win32::{
            Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0},
            System::Threading::{
                OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW,
                TerminateProcess, WaitForSingleObject,
            },
        },
        core::PWSTR,
    };
    struct ProcessHandle(HANDLE);
    impl Drop for ProcessHandle {
        fn drop(&mut self) {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
    let pid = listening_pid(port)?;
    let process = ProcessHandle(
        unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE,
                false,
                pid,
            )
        }
        .map_err(|error| error.to_string())?,
    );
    let mut image = vec![0u16; 32768];
    let mut len = image.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(image.as_mut_ptr()),
            &mut len,
        )
    }
    .map_err(|error| error.to_string())?;
    let image = String::from_utf16_lossy(&image[..len as usize]);
    if !image
        .rsplit('\\')
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case("llama-server.exe"))
    {
        return Err(format!("El proceso {pid} no es llama-server.exe."));
    }
    if listening_pid(port)? != pid {
        return Err(format!(
            "Cambió el proceso que escucha en el puerto {port}."
        ));
    }
    unsafe { TerminateProcess(process.0, 1) }.map_err(|error| error.to_string())?;
    if unsafe { WaitForSingleObject(process.0, 5000) } != WAIT_OBJECT_0 {
        return Err(format!(
            "No se pudo confirmar que el proceso {pid} terminó."
        ));
    }
    Ok(())
}

#[cfg(not(windows))]
async fn stop_external(_: &AppState, _: &ModelInfo, _: u16) -> Result<(), String> {
    Err("Solo se pueden apagar modelos externos en Windows.".into())
}

pub async fn stop(state: &AppState, id: &str) -> Result<ModelInfo, ModelError> {
    let _lifecycle = state.model_lifecycle.lock().await;
    stop_model(state, id).await
}

async fn stop_model(state: &AppState, id: &str) -> Result<ModelInfo, ModelError> {
    let mut data = state.models.lock().await;
    let index = model_index(&data, id).ok_or(ModelError::Unknown)?;
    let Some(run) = data.runs.get_mut(id) else {
        if data.models[index].external {
            let model = &data.models[index];
            let port = model
                .port
                .ok_or_else(|| ModelError::Operation("El modelo no tiene puerto.".into()))?;
            stop_external(state, model, port)
                .await
                .map_err(ModelError::Operation)?;
            clear_external(&mut data, index);
            state.emit_models(&data);
        } else if data.models[index].status != ModelStatus::Off {
            data.models[index].status = ModelStatus::Off;
            data.models[index].ctx_size = None;
            data.models[index].vision.active = false;
            data.models[index].error = None;
            state.emit_models(&data);
        }
        return Ok(data.models[index].clone());
    };
    let mut status = run.status.subscribe();
    run.stop.cancel();
    run.generation.lifetime.cancel();
    drop(run.job.take());
    drop(data);
    status
        .wait_for(|model| !model.status.active())
        .await
        .map(|model| model.clone())
        .map_err(|error| ModelError::Operation(error.to_string()))
}

pub async fn set_model_ctx(
    state: &Arc<AppState>,
    id: &str,
    ctx: Option<u32>,
) -> Result<ModelInfo, String> {
    configure_and_restart(state, id, |model, config| {
        validate_ctx(ctx, model.max_ctx)?;
        config.ctx_override = ctx;
        Ok(())
    })
    .await
}

pub async fn set_model_vision(
    state: &Arc<AppState>,
    id: &str,
    enabled: bool,
) -> Result<ModelInfo, String> {
    configure_and_restart(state, id, |model, config| {
        if model.vision.from_script {
            return Err("El script de inicio controla la visión de este modelo.".into());
        }
        if !model.vision.available {
            return Err("No se encontró un archivo mmproj para este modelo.".into());
        }
        config.vision_enabled = enabled;
        Ok(())
    })
    .await
}

async fn configure_and_restart(
    state: &Arc<AppState>,
    id: &str,
    update: impl FnOnce(&ModelInfo, &mut ModelConfig) -> Result<(), String>,
) -> Result<ModelInfo, String> {
    let _preferences = state.preferences.lock().await;
    let _lifecycle = state.model_lifecycle.lock().await;
    let (model, restart) = {
        let mut data = state.models.lock().await;
        let index = model_index(&data, id).ok_or_else(|| ModelError::Unknown.message())?;
        let model = &data.models[index];
        let restart = if model.external {
            model.status == ModelStatus::On
        } else {
            model.status.active() && data.runs.contains_key(id)
        };
        let mut config = model.config.clone();
        update(model, &mut config)?;
        let model = state.save_model_config(&mut data, index, config).await?;
        (model, restart)
    };
    if restart {
        stop_model(state, id).await.map_err(ModelError::message)?;
        start_model(state, id).await.map_err(ModelError::message)
    } else {
        Ok(model)
    }
}

pub async fn wait_ready(state: &AppState, id: &str) -> Result<ModelInfo, ModelError> {
    let mut status = {
        let data = state.models.lock().await;
        let index = model_index(&data, id).ok_or(ModelError::Unknown)?;
        if data.models[index].status != ModelStatus::Loading {
            return Ok(data.models[index].clone());
        }
        data.runs
            .get(id)
            .expect("loading model run")
            .status
            .subscribe()
    };
    let model = time::timeout(
        LOAD_TIMEOUT,
        status.wait_for(|model| model.status != ModelStatus::Loading),
    )
    .await
    .map_err(|_| ModelError::Operation("El modelo no respondió en 10 minutos.".into()))?
    .map_err(|error| ModelError::Operation(error.to_string()))?;
    Ok(model.clone())
}

fn log_path(state: &AppState, id: &str) -> PathBuf {
    state.dir.join("logs").join(format!("{id}.log"))
}

pub async fn get_log(state: &AppState, id: &str) -> Result<String, ModelError> {
    let log = {
        let data = state.models.lock().await;
        model_index(&data, id).ok_or(ModelError::Unknown)?;
        data.runs.get(id).map(|run| run.log.clone())
    };
    if let Some(log) = log {
        return Ok(log.lock().await.text());
    }
    match fs::File::open(log_path(state, id)).await {
        Ok(file) => {
            let log = Arc::new(Mutex::new(Log::default()));
            capture(file, log.clone()).await;
            Ok(log.lock().await.text())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(ModelError::Operation(error.to_string())),
    }
}

#[cfg(windows)]
pub struct Job(windows::Win32::Foundation::HANDLE);

// The handle is owned by Job and the kernel supports closing it from any thread.
#[cfg(windows)]
unsafe impl Send for Job {}

#[cfg(windows)]
impl Job {
    fn new() -> windows::core::Result<Self> {
        use windows::Win32::System::JobObjects::*;
        let job = Self(unsafe { CreateJobObjectW(None, windows::core::PCWSTR::null())? });
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limits) as u32,
            )?;
        }
        Ok(job)
    }

    fn assign(&self, child: &Child) -> windows::core::Result<()> {
        use windows::Win32::{Foundation::HANDLE, System::JobObjects::AssignProcessToJobObject};
        let raw = child
            .raw_handle()
            .ok_or_else(windows::core::Error::from_win32)?;
        unsafe { AssignProcessToJobObject(self.0, HANDLE(raw)) }
    }
}

#[cfg(windows)]
impl Drop for Job {
    fn drop(&mut self) {
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
    }
}

#[cfg(not(windows))]
pub struct Job;

#[cfg(not(windows))]
impl Job {
    fn new() -> io::Result<Self> {
        Ok(Self)
    }
    fn assign(&self, _: &Child) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{props_ctx_size, props_vision};
    use serde_json::json;

    #[test]
    fn vision_requires_a_boolean_true_from_props() {
        assert!(props_vision(&json!({"modalities": {"vision": true}})));
        assert!(!props_vision(&json!({"modalities": {"vision": "true"}})));
        assert!(!props_vision(&json!({})));
    }

    #[test]
    fn reads_nested_props_context_size_before_root() {
        let props = json!({
            "default_generation_settings": {"n_ctx": 32768},
            "n_ctx": 4096,
        });
        assert_eq!(props_ctx_size(&props), Some(32768));
    }

    #[test]
    fn reads_root_props_context_size_as_fallback() {
        assert_eq!(props_ctx_size(&json!({"n_ctx": 4096})), Some(4096));
        assert_eq!(props_ctx_size(&json!({})), None);
    }
}
