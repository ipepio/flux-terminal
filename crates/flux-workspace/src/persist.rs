//! Persistencia versionada del [`Workspace`](crate::Workspace) en JSON.
//!
//! ## Formato y versión
//!
//! Un único archivo JSON con `version` ([`CURRENT_VERSION`]). Cualquier
//! versión distinta (incluidas las futuras) se rechaza: no hay migraciones
//! implícitas.
//!
//! ## Validación al cargar
//!
//! Se verifica versión, unicidad de IDs (tabs, sesiones y splits son
//! globales y nunca se repiten), `ratio` en 1..=`MAX_RATIO`, foco que existe
//! como hoja de su tab, hojas que referencian sesiones existentes, sesiones
//! sin hojas huérfanas, límites ([`MAX_TABS`], [`MAX_LEAVES`],
//! [`MAX_DEPTH`]) y `active` existente. El contador `next_id` se eleva por
//! encima del máximo ID presente, de modo que las asignaciones futuras no
//! colisionan.
//!
//! ## Carga y escritura
//!
//! - Carga con tamaño acotado ([`MAX_FILE_BYTES`]): el tamaño se comprueba
//!   antes de leer y la lectura se trunca.
//! - Escritura atómica: temporal único creado con `create_new` en el mismo
//!   directorio del destino (nunca se siguen temporales preexistentes: si el
//!   nombre existe se prueba otro), `rename` final y limpieza del propio
//!   temporal si algo falla. Sin daemon y sin `HOME` por defecto: el camino
//!   lo entrega siempre el llamador.
//!
//! ## Qué NO se persiste
//!
//! Procesos, scrollback ni secretos: solo IDs, topología, dirección y ratio,
//! foco y `cwd` explícito de cada sesión.

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{
    MAX_DEPTH, MAX_LEAVES, MAX_RATIO, MAX_SESSIONS, MAX_TABS, Node, Session, SessionId, Tab, TabId,
    Workspace,
};

/// Versión del formato persistido actual.
pub const CURRENT_VERSION: u32 = 1;
/// Tamaño máximo aceptado de un archivo de persistencia (1 MiB).
pub const MAX_FILE_BYTES: u64 = 1 << 20;

/// Errores de persistencia: I/O con mensaje, JSON inválido, versión o
/// validación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersistError {
    /// Error de I/O con mensaje del sistema (sin contenido del archivo).
    Io(String),
    /// JSON inválido o forma inesperada.
    BadJson(String),
    /// Versión distinta de [`CURRENT_VERSION`].
    Version(u32),
    /// IDs duplicados (tabs, sesiones o splits).
    DuplicateId,
    /// La misma sesión referenciada por dos hojas.
    DuplicateLeaf,
    /// ID cero o sin sucesor (reservados).
    InvalidId,
    /// `ratio` fuera de 1..=MAX_RATIO.
    InvalidRatio,
    /// Título de tab vacío, demasiado largo o con caracteres de control.
    InvalidLayout,
    /// La hoja enfocada de una tab no existe como hoja.
    MissingFocus,
    /// Una hoja referencia una sesión inexistente.
    MissingSession,
    /// Una sesión de una tab no la referencia ninguna hoja.
    OrphanSession,
    /// Límites excedidos (tabs, hojas o profundidad).
    Limits,
    /// Archivo mayor que [`MAX_FILE_BYTES`].
    TooLarge(u64),
    /// La tab activa no existe entre las tabs (o `active` es `None` con
    /// tabs presentes).
    MissingActiveTab,
    /// El camino no es un archivo regular.
    NotRegular,
}

impl From<std::io::Error> for PersistError {
    fn from(err: std::io::Error) -> Self {
        PersistError::Io(err.to_string())
    }
}

#[derive(Serialize, Deserialize)]
struct RawWorkspace {
    version: u32,
    next_id: u64,
    active: Option<TabId>,
    tabs: Vec<RawTab>,
}

#[derive(Serialize, Deserialize)]
struct RawTab {
    id: TabId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    focused: SessionId,
    sessions: Vec<Session>,
    root: Node,
}

/// Carga y valida un workspace desde `path` (tamaño acotado).
/// La aplicación debe elegir un directorio de estado de confianza.
pub fn load(path: &Path) -> Result<Workspace, PersistError> {
    #[cfg(target_os = "linux")]
    let file = {
        use rustix::fs::{Mode, OFlags, open};
        let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        File::from(open(path, flags, Mode::empty()).map_err(std::io::Error::from)?)
    };
    #[cfg(not(target_os = "linux"))]
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(PersistError::NotRegular);
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(PersistError::TooLarge(meta.len()));
    }
    // Lectura truncada: protege contra archivos que crecieron tras el
    // chequeo de tamaño.
    let mut buf = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_FILE_BYTES {
        return Err(PersistError::TooLarge(buf.len() as u64));
    }
    let raw: RawWorkspace =
        serde_json::from_slice(&buf).map_err(|e| PersistError::BadJson(e.to_string()))?;
    validate(raw)
}

/// Valida el JSON crudo y construye el [`Workspace`].
fn validate(raw: RawWorkspace) -> Result<Workspace, PersistError> {
    if raw.version != CURRENT_VERSION {
        return Err(PersistError::Version(raw.version));
    }
    if raw.tabs.len() > MAX_TABS {
        return Err(PersistError::Limits);
    }

    // Unicidad global de IDs: tabs, sesiones y splits comparten el contador
    // del workspace, así que no debe repetirse ninguno.
    let session_count: usize = raw.tabs.iter().map(|t| t.sessions.len()).sum();
    if session_count > MAX_SESSIONS {
        return Err(PersistError::Limits);
    }
    let mut ids = HashSet::new();
    for tab in &raw.tabs {
        push_unique(&mut ids, tab.id.as_u64())?;
        for session in &tab.sessions {
            push_unique(&mut ids, session.id.as_u64())?;
        }
        collect_split_ids(&tab.root, &mut ids)?;
    }

    let mut tabs = Vec::with_capacity(raw.tabs.len());
    for raw_tab in raw.tabs {
        if raw_tab
            .title
            .as_deref()
            .is_some_and(|title| !crate::valid_title(title))
        {
            return Err(PersistError::InvalidLayout);
        }
        // Límites por tab y coherencia hoja/sesión/foco.
        let leaves = crate::leaves_of(&raw_tab.root);
        if leaves.len() > MAX_LEAVES || crate::depth_of(&raw_tab.root) > MAX_DEPTH {
            return Err(PersistError::Limits);
        }
        for leaf in &leaves {
            if !raw_tab.sessions.iter().any(|s| s.id == *leaf) {
                return Err(PersistError::MissingSession);
            }
        }
        // Hojas duplicadas: la misma sesión no puede ocupar dos hojas.
        let mut unique = leaves.clone();
        unique.sort();
        unique.dedup();
        if unique.len() != leaves.len() {
            return Err(PersistError::DuplicateLeaf);
        }
        for session in &raw_tab.sessions {
            if !leaves.contains(&session.id) {
                return Err(PersistError::OrphanSession);
            }
        }
        if !leaves.contains(&raw_tab.focused) {
            return Err(PersistError::MissingFocus);
        }
        tabs.push(Tab::new(
            raw_tab.id,
            raw_tab.title,
            raw_tab.sessions,
            raw_tab.root,
            raw_tab.focused,
        ));
    }

    if let Some(active) = raw.active {
        if !tabs.iter().any(|t| t.id() == active) {
            return Err(PersistError::MissingActiveTab);
        }
    } else if !tabs.is_empty() {
        // Con tabs presentes debe haber una tab activa.
        return Err(PersistError::MissingActiveTab);
    }

    // Los IDs a asignar quedan por encima de todos los que ya existen.
    let max_id = ids.into_iter().max().unwrap_or(0);
    let next_id = raw.next_id.max(max_id + 1);

    Ok(Workspace::from_parts(tabs, raw.active, next_id))
}

fn push_unique(ids: &mut HashSet<u64>, id: u64) -> Result<(), PersistError> {
    if id == 0 || id == u64::MAX {
        return Err(PersistError::InvalidId);
    }
    if !ids.insert(id) {
        return Err(PersistError::DuplicateId);
    }
    Ok(())
}

/// Recoge los IDs de split verificando unicidad y ratio.
fn collect_split_ids(node: &Node, ids: &mut HashSet<u64>) -> Result<(), PersistError> {
    match node {
        Node::Leaf { .. } => Ok(()),
        Node::Split {
            id,
            ratio,
            first,
            second,
            ..
        } => {
            push_unique(ids, id.as_u64())?;
            if *ratio == 0 || *ratio > MAX_RATIO {
                return Err(PersistError::InvalidRatio);
            }
            collect_split_ids(first, ids)?;
            collect_split_ids(second, ids)
        }
    }
}

/// Guarda `ws` en `path` de forma atómica: temporal único en el mismo
/// directorio, `rename` y limpieza del propio temporal si algo falla.
/// No sincroniza el directorio padre; no garantiza persistir tras un apagón.
/// El formato JSON v1 solo admite cwd representables como UTF-8.
pub fn save(path: &Path, ws: &Workspace) -> Result<(), PersistError> {
    let (tabs, active, next_id) = ws.parts();
    let raw = RawWorkspace {
        version: CURRENT_VERSION,
        next_id,
        active,
        tabs: tabs
            .iter()
            .map(|tab| RawTab {
                id: tab.id(),
                title: tab.title().map(str::to_owned),
                focused: tab.focused_session(),
                sessions: tab.sessions().to_vec(),
                root: tab.root().clone(),
            })
            .collect(),
    };
    let json =
        serde_json::to_string_pretty(&raw).map_err(|e| PersistError::BadJson(e.to_string()))?;
    if json.len() as u64 > MAX_FILE_BYTES {
        return Err(PersistError::TooLarge(json.len() as u64));
    }

    let dir = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let stem = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "workspace".to_string());

    // Temporal único: `create_new` falla si el nombre ya existe, así nunca
    // se siguen ni se pisan temporales preexistentes.
    let pid = std::process::id();
    let mut temp: Option<(PathBuf, File)> = None;
    for attempt in 0..64u32 {
        let candidate = dir.join(format!(".{stem}.tmp-{pid}-{attempt}"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        // Temporales 0600 en Linux: no exponen el cwd a otros usuarios.
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&candidate) {
            Ok(file) => {
                temp = Some((candidate, file));
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(PersistError::Io(err.to_string())),
        }
    }
    let (temp_path, file) = match temp {
        Some(pair) => pair,
        None => return Err(PersistError::Io("sin nombre temporal único".into())),
    };

    if let Err(err) = write_all(&file, &json) {
        let _ = std::fs::remove_file(&temp_path);
        return Err(err);
    }
    if let Err(err) = std::fs::rename(&temp_path, path) {
        let _ = std::fs::remove_file(&temp_path);
        return Err(PersistError::from(err));
    }
    Ok(())
}

fn write_all(file: &File, json: &str) -> Result<(), PersistError> {
    let mut file = file;
    file.write_all(json.as_bytes())?;
    file.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Direction, Node, Workspace};
    use std::path::PathBuf;

    fn cwd() -> PathBuf {
        PathBuf::from("/tmp/flux-p2-persist")
    }

    #[test]
    fn save_too_large_preserves_previous_layout() {
        let dir = temp_dir("save-too-large");
        let path = dir.join("workspace.json");
        let mut ws = Workspace::new();
        save(&path, &ws).unwrap();
        ws.create_tab(PathBuf::from("x".repeat(MAX_FILE_BYTES as usize)))
            .unwrap();
        assert!(matches!(save(&path, &ws), Err(PersistError::TooLarge(_))));
        assert_eq!(load(&path).unwrap(), Workspace::new());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_reserved_ids_including_split() {
        for id in [0, u64::MAX] {
            assert_eq!(
                push_unique(&mut HashSet::new(), id),
                Err(PersistError::InvalidId)
            );
            let root = serde_json::from_value(serde_json::json!({"Split": {
                "id": id, "direction": "Horizontal", "ratio": 500,
                "first": {"Leaf": {"session": 2}}, "second": {"Leaf": {"session": 4}}
            }}))
            .unwrap();
            assert_eq!(
                collect_split_ids(&root, &mut HashSet::new()),
                Err(PersistError::InvalidId)
            );
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "flux-p2-persist-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Roundtrip: guardar y cargar conserva IDs, topología, foco, ratio y
    /// `cwd`; tras cargar, las asignaciones nuevas no colisionan.
    #[test]
    fn roundtrip_persistencia() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("workspace.json");
        let mut ws = Workspace::new();
        let tab = ws.create_tab(cwd()).unwrap();
        let original = ws.focused_session().unwrap();
        let new = ws.split_focused(Direction::Horizontal).unwrap();
        let split = match ws.tabs()[0].root() {
            Node::Split { id, .. } => *id,
            _ => panic!("esperaba split"),
        };
        ws.set_ratio(split, 250).unwrap();
        save(&path, &ws).unwrap();

        let loaded = load(&path).unwrap();
        assert_eq!(loaded.tabs(), ws.tabs());
        assert_eq!(loaded.active_tab_id(), ws.active_tab_id());
        assert_eq!(loaded.focused_session(), ws.focused_session());
        let tab = loaded.tabs().iter().find(|t| t.id() == tab).unwrap();
        assert_eq!(tab.leaves(), vec![original, new]);
        assert_eq!(tab.session(original).unwrap().cwd, cwd());
        let tab_id = tab.id();

        // IDs futuros sin colisión tras cargar.
        let mut loaded = loaded;
        let fresh = loaded.create_tab(cwd()).unwrap();
        assert!(fresh.as_u64() > tab_id.as_u64());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn titulo_opcional_compatible_con_v1_y_validado_al_cargar() {
        let dir = temp_dir("title");
        let path = dir.join("workspace.json");
        let mut ws = Workspace::new();
        let id = ws.create_tab(cwd()).unwrap();
        save(&path, &ws).unwrap();
        let mut json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(json["tabs"][0].get("title").is_none());
        assert_eq!(load(&path).unwrap().tabs()[0].title(), None);

        ws.rename_tab(id, Some("  Edición  ".into())).unwrap();
        save(&path, &ws).unwrap();
        assert_eq!(load(&path).unwrap().tabs()[0].title(), Some("Edición"));

        for invalid in [String::new(), "   ".into(), "a\nb".into(), "á".repeat(65)] {
            json["tabs"][0]["title"] = invalid.into();
            std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
            assert_eq!(load(&path), Err(PersistError::InvalidLayout));
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Escritura atómica: un temporal preexistente con el nombre del primer
    /// intento se ignora (no se sigue ni se pisa) y el guardado tiene éxito.
    #[test]
    fn temporal_preexistente_no_se_sigue() {
        let dir = temp_dir("temporal");
        let path = dir.join("workspace.json");
        let ws = Workspace::new();
        // Temporal "rancio" con el nombre que usaría el intento 0.
        let stale = dir.join(format!(".workspace.json.tmp-{}-0", std::process::id()));
        std::fs::write(&stale, b"rancio").unwrap();
        save(&path, &ws).unwrap();
        assert!(path.exists());
        assert_eq!(std::fs::read(&stale).unwrap(), b"rancio");
        // El temporal propio ya no queda (renamed).
        let leftover = dir.join(format!(".workspace.json.tmp-{}-1", std::process::id()));
        assert!(!leftover.exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Restauración inválida: versión, IDs duplicados, ratio, foco, sesiones
    /// huérfanas/sesion faltante, límite y tamaño excedido rechazan con
    /// error explícito.
    #[test]
    fn restauracion_invalida() {
        let dir = temp_dir("invalida");
        let path = dir.join("workspace.json");

        let write = |body: &str| {
            std::fs::write(&path, body).unwrap();
            load(&path)
        };

        // JSON inválido.
        assert!(matches!(write("no es json"), Err(PersistError::BadJson(_))));
        // Versión futura.
        assert_eq!(
            write(r#"{"version":2,"next_id":1,"active":null,"tabs":[]}"#),
            Err(PersistError::Version(2))
        );
        // Tabs vacías son válidas.
        assert!(write(r#"{"version":1,"next_id":1,"active":null,"tabs":[]}"#).is_ok());
        // IDs duplicados entre tabs.
        assert_eq!(
            write(
                r#"{"version":1,"next_id":9,"active":null,"tabs":[
                    {"id":1,"focused":2,"sessions":[{"id":2,"cwd":"/a"}],"root":{"Leaf":{"session":2}}},
                    {"id":1,"focused":2,"sessions":[{"id":2,"cwd":"/a"}],"root":{"Leaf":{"session":2}}}
                ]}"#
            ),
            Err(PersistError::DuplicateId)
        );
        // Ratio fuera de rango.
        assert_eq!(
            write(
                r#"{"version":1,"next_id":9,"active":null,"tabs":[
                    {"id":1,"focused":2,"sessions":[{"id":2,"cwd":"/a"},{"id":3,"cwd":"/b"}],
                     "root":{"Split":{"id":4,"direction":"Horizontal","ratio":0,
                       "first":{"Leaf":{"session":2}},"second":{"Leaf":{"session":3}}}}}
                ]}"#
            ),
            Err(PersistError::InvalidRatio)
        );
        // Foco inexistente.
        assert_eq!(
            write(
                r#"{"version":1,"next_id":9,"active":null,"tabs":[
                    {"id":1,"focused":77,"sessions":[{"id":2,"cwd":"/a"}],"root":{"Leaf":{"session":2}}}
                ]}"#
            ),
            Err(PersistError::MissingFocus)
        );
        // Hoja con sesión inexistente.
        assert_eq!(
            write(
                r#"{"version":1,"next_id":9,"active":null,"tabs":[
                    {"id":1,"focused":2,"sessions":[],"root":{"Leaf":{"session":2}}}
                ]}"#
            ),
            Err(PersistError::MissingSession)
        );
        // Sesión huérfana (sin hoja).
        assert_eq!(
            write(
                r#"{"version":1,"next_id":9,"active":null,"tabs":[
                    {"id":1,"focused":2,"sessions":[{"id":2,"cwd":"/a"},{"id":3,"cwd":"/b"}],"root":{"Leaf":{"session":2}}}
                ]}"#
            ),
            Err(PersistError::OrphanSession)
        );
        // Tab activa inexistente.
        assert_eq!(
            write(
                r#"{"version":1,"next_id":9,"active":55,"tabs":[
                    {"id":1,"focused":2,"sessions":[{"id":2,"cwd":"/a"}],"root":{"Leaf":{"session":2}}}
                ]}"#
            ),
            Err(PersistError::MissingActiveTab)
        );
        // Tamaño excedido.
        let big = "x".repeat(MAX_FILE_BYTES as usize + 1);
        std::fs::write(&path, big).unwrap();
        assert!(matches!(load(&path), Err(PersistError::TooLarge(_))));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// `next_id` por debajo del máximo presente se eleva: asignaciones
    /// futuras sin colisión.
    #[test]
    fn next_id_elevado_sin_colision() {
        let dir = temp_dir("nextid");
        let path = dir.join("workspace.json");
        std::fs::write(
            &path,
            r#"{"version":1,"next_id":1,"active":40,"tabs":[
                {"id":40,"focused":41,"sessions":[{"id":41,"cwd":"/a"}],"root":{"Leaf":{"session":41}}}
            ]}"#,
        )
        .unwrap();
        let mut loaded = load(&path).unwrap();
        let fresh = loaded.create_tab(cwd()).unwrap();
        assert!(fresh.as_u64() > 41);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Hojas duplicadas (misma sesión en dos hojas), ID cero, `active`
    /// `None` con tabs y cap global de sesiones al cargar.
    #[test]
    fn validacion_hojas_duplicadas_id0_active_none_y_cap() {
        let dir = temp_dir("validacion");
        let path = dir.join("workspace.json");
        let write = |body: &str| {
            std::fs::write(&path, body).unwrap();
            load(&path)
        };

        // Misma sesión en dos hojas.
        assert_eq!(
            write(
                r#"{"version":1,"next_id":9,"active":1,"tabs":[
                    {"id":1,"focused":2,"sessions":[{"id":2,"cwd":"/a"}],
                     "root":{"Split":{"id":4,"direction":"Horizontal","ratio":500,
                       "first":{"Leaf":{"session":2}},"second":{"Leaf":{"session":2}}}}}
                ]}"#
            ),
            Err(PersistError::DuplicateLeaf)
        );
        // ID cero de tab.
        assert_eq!(
            write(
                r#"{"version":1,"next_id":9,"active":1,"tabs":[
                    {"id":0,"focused":2,"sessions":[{"id":2,"cwd":"/a"}],"root":{"Leaf":{"session":2}}}
                ]}"#
            ),
            Err(PersistError::InvalidId)
        );
        // ID cero de sesión.
        assert_eq!(
            write(
                r#"{"version":1,"next_id":9,"active":1,"tabs":[
                    {"id":1,"focused":0,"sessions":[{"id":0,"cwd":"/a"}],"root":{"Leaf":{"session":0}}}
                ]}"#
            ),
            Err(PersistError::InvalidId)
        );
        // `active` None con tabs presentes.
        assert_eq!(
            write(
                r#"{"version":1,"next_id":9,"active":null,"tabs":[
                    {"id":1,"focused":2,"sessions":[{"id":2,"cwd":"/a"}],"root":{"Leaf":{"session":2}}}
                ]}"#
            ),
            Err(PersistError::MissingActiveTab)
        );
        // Cap global de sesiones: 33 sesiones con ≤32 tabs.
        let mut json = String::from(r#"{"version":1,"next_id":200,"active":1,"tabs":["#);
        json.push_str(
            r#"{"id":1,"focused":2,"sessions":[{"id":2,"cwd":"/a"},{"id":3,"cwd":"/b"}],
               "root":{"Split":{"id":4,"direction":"Horizontal","ratio":500,
                 "first":{"Leaf":{"session":2}},"second":{"Leaf":{"session":3}}}}}"#,
        );
        for i in 0..31u64 {
            json.push(',');
            let tab_id = 5 + i * 2;
            let ses_id = tab_id + 1;
            json.push_str(&format!(
                r#"{{"id":{tab_id},"focused":{ses_id},"sessions":[{{"id":{ses_id},"cwd":"/a"}}],"root":{{"Leaf":{{"session":{ses_id}}}}}}}"#
            ));
        }
        json.push_str("]}");
        assert_eq!(write(&json), Err(PersistError::Limits));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Carga rechaza caminos no-regulares (directorios) y los temporales
    /// quedan en 0600 en Linux.
    #[test]
    fn no_regular_y_permisos_temporales() {
        let dir = temp_dir("permisos");
        let path = dir.join("workspace.json");
        // Directorio como camino de persistencia.
        assert_eq!(load(&dir), Err(PersistError::NotRegular));
        // Temporales y destino en 0600.
        let mut ws = Workspace::new();
        ws.create_tab(cwd()).unwrap();
        save(&path, &ws).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
