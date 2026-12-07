//! The local library: one SQLite file holding Spaces, canvases and their elements.
//!
//! `~/Library/Application Support/OpenCanvas/library.sqlite`, or the path in `$OPENCANVAS_STORE`
//! (tests and benchmarks). WAL mode, forward-only migrations recorded in `schema_meta`.
//! Elements are stored as JSON with their id, z, version and deletion flag in columns.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;

use oc_model::Element;
use oc_model::element::{new_id, now_ms};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

pub type Result<T> = std::result::Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Forward-only migrations. Never edit one that has shipped; add a new one.
const MIGRATIONS: &[&str] = &[
    // 1: spaces, canvases, elements
    "CREATE TABLE spaces (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        color TEXT NOT NULL,
        sort TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
     );
     CREATE TABLE canvases (
        id TEXT PRIMARY KEY,
        space_id TEXT NOT NULL REFERENCES spaces(id),
        name TEXT NOT NULL,
        camera TEXT,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        opened_at INTEGER
     );
     CREATE TABLE elements (
        canvas_id TEXT NOT NULL REFERENCES canvases(id),
        id TEXT NOT NULL,
        z TEXT NOT NULL,
        version INTEGER NOT NULL,
        is_deleted INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        data TEXT NOT NULL,
        PRIMARY KEY (canvas_id, id)
     );
     CREATE INDEX elements_by_canvas_z ON elements(canvas_id, z);",
    // 2: Space icons and last canvas; canvas order, pinning and archiving
    "ALTER TABLE spaces ADD COLUMN icon TEXT NOT NULL DEFAULT '';
     ALTER TABLE spaces ADD COLUMN last_canvas_id TEXT;
     ALTER TABLE spaces ADD COLUMN archived_at INTEGER;
     ALTER TABLE canvases ADD COLUMN sort TEXT NOT NULL DEFAULT '';
     ALTER TABLE canvases ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE canvases ADD COLUMN archived_at INTEGER;
     UPDATE spaces SET sort = '00000000' WHERE sort = 'a0';",
    // 3: image (and other file) bytes, once per library, keyed by SHA-256
    "CREATE TABLE assets (
        id TEXT PRIMARY KEY,
        mime TEXT NOT NULL,
        data BLOB NOT NULL,
        created_at INTEGER NOT NULL
     );",
];

/// Colours offered for new Spaces, in order (the default Space uses the first).
pub const SPACE_COLORS: &[&str] = &["#5a63d8", "#c2600f", "#2f8a5f", "#b0417a", "#2f7fb8", "#8a5cc2", "#b8962f", "#5f6b7a"];

#[derive(Clone, Debug, PartialEq)]
pub struct SpaceInfo {
    pub id: String,
    pub name: String,
    pub color: String,
    pub icon: String,
    pub last_canvas_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasItem {
    pub id: String,
    pub space_id: String,
    pub name: String,
    pub pinned: bool,
    pub updated_at: i64,
}

/// Sort keys for `n` items in order: fixed width, so text order is list order.
fn sort_key(i: usize) -> String {
    format!("{:08}", i * 1024)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub pan_x: f64,
    pub pan_y: f64,
    pub zoom: f64,
}

#[derive(Clone, Debug)]
pub struct CanvasInfo {
    pub id: String,
    pub name: String,
    pub space_id: String,
    pub space_name: String,
    pub space_color: String,
    pub camera: Option<Camera>,
}

pub struct Store {
    conn: Connection,
    path: PathBuf,
}

impl Store {
    /// `$OPENCANVAS_STORE`, else `~/Library/Application Support/OpenCanvas/library.sqlite`.
    pub fn default_path() -> PathBuf {
        if let Some(p) = std::env::var_os("OPENCANVAS_STORE") {
            return PathBuf::from(p);
        }
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        home.join("Library/Application Support/OpenCanvas/library.sqlite")
    }

    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(err)?;
        }
        let conn = Connection::open(path).map_err(err)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             CREATE TABLE IF NOT EXISTS schema_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
        )
        .map_err(err)?;
        let mut store = Self { conn, path: path.to_path_buf() };
        store.migrate()?;
        Ok(store)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn schema_version(&self) -> Result<usize> {
        let v: Option<String> = self
            .conn
            .query_row("SELECT value FROM schema_meta WHERE key = 'schema_version'", [], |r| r.get(0))
            .optional()
            .map_err(err)?;
        Ok(v.and_then(|s| s.parse().ok()).unwrap_or(0))
    }

    fn migrate(&mut self) -> Result<()> {
        let current = self.schema_version()?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(current) {
            let tx = self.conn.transaction().map_err(err)?;
            tx.execute_batch(sql).map_err(err)?;
            tx.execute(
                "INSERT INTO schema_meta (key, value) VALUES ('schema_version', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![(i + 1).to_string()],
            )
            .map_err(err)?;
            tx.commit().map_err(err)?;
        }
        Ok(())
    }

    /// The most recently opened canvas, creating a default Space and canvas on first launch.
    pub fn open_default_canvas(&mut self) -> Result<CanvasInfo> {
        let existing: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM canvases WHERE archived_at IS NULL ORDER BY COALESCE(opened_at, 0) DESC, created_at DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        let id = match existing {
            Some(id) => id,
            None => {
                let now = now_ms();
                let space = new_id();
                let canvas = new_id();
                let tx = self.conn.transaction().map_err(err)?;
                tx.execute(
                    "INSERT INTO spaces (id, name, color, sort, created_at, updated_at) VALUES (?1, 'My Space', '#5a63d8', '00000000', ?2, ?2)",
                    params![space, now],
                )
                .map_err(err)?;
                tx.execute(
                    "INSERT INTO canvases (id, space_id, name, created_at, updated_at) VALUES (?1, ?2, 'Untitled Canvas', ?3, ?3)",
                    params![canvas, space, now],
                )
                .map_err(err)?;
                tx.commit().map_err(err)?;
                canvas
            }
        };
        self.mark_opened(&id)?;
        self.canvas_info(&id)
    }

    pub fn canvas_info(&self, id: &str) -> Result<CanvasInfo> {
        self.conn
            .query_row(
                "SELECT c.id, c.name, s.id, s.name, s.color, c.camera FROM canvases c JOIN spaces s ON s.id = c.space_id WHERE c.id = ?1",
                params![id],
                |r| {
                    let camera: Option<String> = r.get(5)?;
                    Ok(CanvasInfo {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        space_id: r.get(2)?,
                        space_name: r.get(3)?,
                        space_color: r.get(4)?,
                        camera: camera.and_then(|c| serde_json::from_str(&c).ok()),
                    })
                },
            )
            .map_err(err)
    }

    /// Every element of a canvas, deleted ones included, in z order.
    /// Stores a file's bytes under its id (SHA-256 hex) unless they are there already.
    pub fn put_asset(&self, id: &str, mime: &str, data: &[u8]) -> Result<()> {
        self.conn
            .execute(
                "INSERT OR IGNORE INTO assets (id, mime, data, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![id, mime, data, now_ms()],
            )
            .map_err(err)?;
        Ok(())
    }

    /// A stored file: its MIME type and bytes.
    pub fn asset(&self, id: &str) -> Result<Option<(String, Vec<u8>)>> {
        self.conn
            .query_row("SELECT mime, data FROM assets WHERE id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
            .map_err(err)
    }

    pub fn load_elements(&self, canvas_id: &str) -> Result<Vec<Element>> {
        let mut stmt = self
            .conn
            .prepare("SELECT data FROM elements WHERE canvas_id = ?1 ORDER BY z, id")
            .map_err(err)?;
        let rows = stmt
            .query_map(params![canvas_id], |r| r.get::<_, String>(0))
            .map_err(err)?;
        let mut out = Vec::new();
        for row in rows {
            let json = row.map_err(err)?;
            match serde_json::from_str::<Element>(&json) {
                Ok(e) => out.push(e),
                Err(e) => log::warn!("skipping unreadable element: {e}"),
            }
        }
        Ok(out)
    }

    /// Upserts elements in one transaction. An older version never overwrites a newer one.
    pub fn save_elements(&mut self, canvas_id: &str, elements: &[Element]) -> Result<()> {
        if elements.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction().map_err(err)?;
        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO elements (canvas_id, id, z, version, is_deleted, updated_at, data)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT(canvas_id, id) DO UPDATE SET
                        z = excluded.z, version = excluded.version, is_deleted = excluded.is_deleted,
                        updated_at = excluded.updated_at, data = excluded.data
                     WHERE excluded.version >= elements.version",
                )
                .map_err(err)?;
            for e in elements {
                let json = serde_json::to_string(e).map_err(err)?;
                stmt.execute(params![canvas_id, e.id, e.z, e.version, e.is_deleted, e.updated_at, json])
                    .map_err(err)?;
            }
        }
        tx.execute("UPDATE canvases SET updated_at = ?2 WHERE id = ?1", params![canvas_id, now_ms()])
            .map_err(err)?;
        tx.commit().map_err(err)
    }

    /// Spaces that are not archived, in sidebar order.
    pub fn spaces(&self) -> Result<Vec<SpaceInfo>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, color, icon, last_canvas_id FROM spaces WHERE archived_at IS NULL ORDER BY sort, created_at")
            .map_err(err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(SpaceInfo { id: r.get(0)?, name: r.get(1)?, color: r.get(2)?, icon: r.get(3)?, last_canvas_id: r.get(4)? })
            })
            .map_err(err)?;
        rows.collect::<std::result::Result<_, _>>().map_err(err)
    }

    /// Canvases of a Space that are not archived: pinned first, then in the user's order,
    /// then newest first.
    pub fn canvases(&self, space_id: &str) -> Result<Vec<CanvasItem>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, space_id, name, pinned, updated_at FROM canvases
                 WHERE space_id = ?1 AND archived_at IS NULL ORDER BY pinned DESC, sort, created_at DESC",
            )
            .map_err(err)?;
        let rows = stmt
            .query_map(params![space_id], |r| {
                Ok(CanvasItem { id: r.get(0)?, space_id: r.get(1)?, name: r.get(2)?, pinned: r.get(3)?, updated_at: r.get(4)? })
            })
            .map_err(err)?;
        rows.collect::<std::result::Result<_, _>>().map_err(err)
    }

    /// A new Space, last in the order; the colour cycles through `SPACE_COLORS`.
    pub fn create_space(&mut self, name: &str) -> Result<SpaceInfo> {
        let count: i64 = self.conn.query_row("SELECT COUNT(*) FROM spaces", [], |r| r.get(0)).map_err(err)?;
        let color = SPACE_COLORS[count as usize % SPACE_COLORS.len()];
        let id = new_id();
        let now = now_ms();
        self.conn
            .execute(
                "INSERT INTO spaces (id, name, color, sort, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
                params![id, name, color, sort_key(count as usize + 1), now],
            )
            .map_err(err)?;
        Ok(SpaceInfo { id, name: name.into(), color: color.into(), icon: String::new(), last_canvas_id: None })
    }

    /// A new, empty canvas at the top of its Space.
    pub fn create_canvas(&mut self, space_id: &str, name: &str) -> Result<CanvasItem> {
        let id = new_id();
        let now = now_ms();
        self.conn
            .execute(
                "INSERT INTO canvases (id, space_id, name, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
                params![id, space_id, name, now],
            )
            .map_err(err)?;
        Ok(CanvasItem { id, space_id: space_id.into(), name: name.into(), pinned: false, updated_at: now })
    }

    pub fn rename_space(&mut self, id: &str, name: &str) -> Result<()> {
        self.exec("UPDATE spaces SET name = ?2, updated_at = ?3 WHERE id = ?1", params![id, name, now_ms()])
    }

    pub fn set_space_style(&mut self, id: &str, color: &str, icon: &str) -> Result<()> {
        self.exec("UPDATE spaces SET color = ?2, icon = ?3, updated_at = ?4 WHERE id = ?1", params![id, color, icon, now_ms()])
    }

    pub fn rename_canvas(&mut self, id: &str, name: &str) -> Result<()> {
        self.exec("UPDATE canvases SET name = ?2, updated_at = ?3 WHERE id = ?1", params![id, name, now_ms()])
    }

    pub fn set_pinned(&mut self, id: &str, pinned: bool) -> Result<()> {
        self.exec("UPDATE canvases SET pinned = ?2 WHERE id = ?1", params![id, pinned])
    }

    /// Hides a canvas (it and its shapes stay in the file); `restore` brings it back.
    pub fn archive_canvas(&mut self, id: &str, archived: bool) -> Result<()> {
        let at = archived.then(now_ms);
        self.exec("UPDATE canvases SET archived_at = ?2 WHERE id = ?1", params![id, at])?;
        if archived {
            self.exec("UPDATE spaces SET last_canvas_id = NULL WHERE last_canvas_id = ?1", params![id])?;
        }
        Ok(())
    }

    /// Hides a Space and its canvases; the last Space cannot be archived.
    pub fn archive_space(&mut self, id: &str) -> Result<()> {
        if self.spaces()?.len() <= 1 {
            return Err("the last Space cannot be archived".into());
        }
        self.exec("UPDATE spaces SET archived_at = ?2 WHERE id = ?1", params![id, now_ms()])
    }

    /// Sets the order of Spaces from a list of their ids.
    pub fn reorder_spaces(&mut self, ids: &[String]) -> Result<()> {
        let tx = self.conn.transaction().map_err(err)?;
        for (i, id) in ids.iter().enumerate() {
            tx.execute("UPDATE spaces SET sort = ?2 WHERE id = ?1", params![id, sort_key(i)]).map_err(err)?;
        }
        tx.commit().map_err(err)
    }

    /// Sets the order of a Space's canvases from a list of their ids.
    pub fn reorder_canvases(&mut self, ids: &[String]) -> Result<()> {
        let tx = self.conn.transaction().map_err(err)?;
        for (i, id) in ids.iter().enumerate() {
            tx.execute("UPDATE canvases SET sort = ?2 WHERE id = ?1", params![id, sort_key(i)]).map_err(err)?;
        }
        tx.commit().map_err(err)
    }

    /// Marks a canvas as open: most recent overall, and the one its Space reopens.
    pub fn mark_opened(&mut self, canvas_id: &str) -> Result<()> {
        self.exec("UPDATE canvases SET opened_at = ?2 WHERE id = ?1", params![canvas_id, now_ms()])?;
        self.exec(
            "UPDATE spaces SET last_canvas_id = ?1 WHERE id = (SELECT space_id FROM canvases WHERE id = ?1)",
            params![canvas_id],
        )
    }

    /// The canvas a Space opens on: its last one, else its first, else a new one.
    pub fn canvas_for_space(&mut self, space_id: &str) -> Result<String> {
        let last: Option<String> = self
            .conn
            .query_row(
                "SELECT c.id FROM spaces s JOIN canvases c ON c.id = s.last_canvas_id
                 WHERE s.id = ?1 AND c.archived_at IS NULL",
                params![space_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        if let Some(id) = last {
            return Ok(id);
        }
        if let Some(first) = self.canvases(space_id)?.into_iter().next() {
            return Ok(first.id);
        }
        Ok(self.create_canvas(space_id, "Untitled Canvas")?.id)
    }

    fn exec(&self, sql: &str, p: impl rusqlite::Params) -> Result<()> {
        self.conn.execute(sql, p).map(|_| ()).map_err(err)
    }

    pub fn save_camera(&mut self, canvas_id: &str, camera: Camera) -> Result<()> {
        let json = serde_json::to_string(&camera).map_err(err)?;
        self.conn
            .execute("UPDATE canvases SET camera = ?2 WHERE id = ?1", params![canvas_id, json])
            .map(|_| ())
            .map_err(err)
    }
}

enum Msg {
    Elements(String, Vec<Element>),
    Camera(String, Camera),
    Flush(Sender<()>),
}

/// Saves on a background thread with its own connection, so drawing never waits on disk.
pub struct Saver {
    tx: Option<Sender<Msg>>,
    handle: Option<JoinHandle<()>>,
}

impl Saver {
    pub fn start(path: PathBuf) -> Result<Self> {
        // Open (and migrate) up front so errors surface to the caller.
        let mut store = Store::open(&path)?;
        let (tx, rx) = mpsc::channel::<Msg>();
        let handle = std::thread::Builder::new()
            .name("opencanvas-saver".into())
            .spawn(move || {
                while let Ok(first) = rx.recv() {
                    // Coalesce whatever queued up meanwhile: one transaction per canvas.
                    let mut batch = vec![first];
                    batch.extend(rx.try_iter());
                    let mut camera: Option<(String, Camera)> = None;
                    let mut flushes = Vec::new();
                    let mut elements: Vec<(String, Vec<Element>)> = Vec::new();
                    for m in batch {
                        match m {
                            Msg::Elements(c, v) => match elements.iter_mut().find(|(id, _)| *id == c) {
                                Some((_, all)) => all.extend(v),
                                None => elements.push((c, v)),
                            },
                            Msg::Camera(c, cam) => camera = Some((c, cam)),
                            Msg::Flush(done) => flushes.push(done),
                        }
                    }
                    for (c, v) in elements {
                        if let Err(e) = store.save_elements(&c, &v) {
                            log::error!("save failed: {e}");
                        }
                    }
                    if let Some((c, cam)) = camera {
                        if let Err(e) = store.save_camera(&c, cam) {
                            log::error!("camera save failed: {e}");
                        }
                    }
                    for f in flushes {
                        let _ = f.send(());
                    }
                }
            })
            .map_err(err)?;
        Ok(Self { tx: Some(tx), handle: Some(handle) })
    }

    pub fn save(&self, canvas_id: &str, elements: Vec<Element>) {
        if !elements.is_empty() {
            if let Some(tx) = &self.tx {
                let _ = tx.send(Msg::Elements(canvas_id.to_string(), elements));
            }
        }
    }

    pub fn save_camera(&self, canvas_id: &str, camera: Camera) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Camera(canvas_id.to_string(), camera));
        }
    }

    /// Blocks until everything sent so far is on disk.
    pub fn flush(&self) {
        if let Some(tx) = &self.tx {
            let (done, wait) = mpsc::channel();
            if tx.send(Msg::Flush(done)).is_ok() {
                let _ = wait.recv();
            }
        }
    }
}

impl Drop for Saver {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oc_model::kurbo::Rect;
    use oc_model::{Kind, Style};

    fn temp_store(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oc-store-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("library.sqlite")
    }

    fn rect(z: &str) -> Element {
        Element::new(Kind::Rectangle, Rect::new(0.0, 0.0, 10.0, 10.0), Style::default(), z.into())
    }

    #[test]
    fn migrating_twice_is_a_no_op() {
        let path = temp_store("migrate");
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), MIGRATIONS.len());
        drop(s);
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), MIGRATIONS.len());
    }

    #[test]
    fn first_launch_creates_one_default_canvas() {
        let path = temp_store("default");
        let mut s = Store::open(&path).unwrap();
        let a = s.open_default_canvas().unwrap();
        let b = s.open_default_canvas().unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(a.space_name, "My Space");
        assert!(a.camera.is_none());
    }

    #[test]
    fn elements_and_camera_round_trip_and_old_versions_lose() {
        let path = temp_store("roundtrip");
        let mut s = Store::open(&path).unwrap();
        let canvas = s.open_default_canvas().unwrap().id;
        let mut a = rect("a0");
        let b = rect("a1");
        s.save_elements(&canvas, &[a.clone(), b.clone()]).unwrap();
        // A newer version wins, an older one is ignored.
        let stale = a.clone();
        a.x = 99.0;
        a.touch();
        a.is_deleted = true;
        s.save_elements(&canvas, &[a.clone()]).unwrap();
        s.save_elements(&canvas, &[stale]).unwrap();
        s.save_camera(&canvas, Camera { pan_x: 10.0, pan_y: -5.0, zoom: 1.5 }).unwrap();
        drop(s);

        let s = Store::open(&path).unwrap();
        let loaded = s.load_elements(&canvas).unwrap();
        assert_eq!(loaded, vec![a, b]);
        assert!(loaded[0].is_deleted, "deleted shapes stay deleted");
        assert_eq!(s.canvas_info(&canvas).unwrap().camera.unwrap().zoom, 1.5);
    }

    #[test]
    fn spaces_and_canvases_crud() {
        let path = temp_store("crud");
        let mut s = Store::open(&path).unwrap();
        let first = s.open_default_canvas().unwrap();
        let work = s.create_space("Work").unwrap();
        assert_eq!(s.spaces().unwrap().iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["My Space", "Work"]);
        assert_ne!(work.color, first.space_color);
        // An empty Space opens on a new canvas, then reopens the same one.
        let c = s.canvas_for_space(&work.id).unwrap();
        assert_eq!(s.canvas_for_space(&work.id).unwrap(), c);
        let b = s.create_canvas(&work.id, "Plan").unwrap();
        s.mark_opened(&b.id).unwrap();
        assert_eq!(s.canvas_for_space(&work.id).unwrap(), b.id, "a Space reopens its last canvas");
        s.rename_canvas(&b.id, "Roadmap").unwrap();
        s.reorder_canvases(&[c.clone(), b.id.clone()]).unwrap();
        assert_eq!(s.canvases(&work.id).unwrap().iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Untitled Canvas", "Roadmap"]);
        s.set_pinned(&b.id, true).unwrap();
        assert_eq!(s.canvases(&work.id).unwrap()[0].id, b.id, "pinned first");
        s.archive_canvas(&b.id, true).unwrap();
        assert_eq!(s.canvases(&work.id).unwrap().len(), 1);
        assert_eq!(s.canvas_for_space(&work.id).unwrap(), c, "archived last canvas falls back");
        s.archive_canvas(&b.id, false).unwrap();
        assert_eq!(s.canvases(&work.id).unwrap().len(), 2);
        s.set_space_style(&work.id, "#2f8a5f", "🧭").unwrap();
        s.rename_space(&work.id, "Office").unwrap();
        s.reorder_spaces(&[work.id.clone(), first.space_id.clone()]).unwrap();
        let sp = s.spaces().unwrap();
        assert_eq!((sp[0].name.as_str(), sp[0].icon.as_str(), sp[0].color.as_str()), ("Office", "🧭", "#2f8a5f"));
        s.archive_space(&work.id).unwrap();
        assert!(s.archive_space(&first.space_id).is_err(), "the last Space stays");
    }

    #[test]
    fn saver_writes_in_the_background() {
        let path = temp_store("saver");
        let canvas = Store::open(&path).unwrap().open_default_canvas().unwrap().id;
        let saver = Saver::start(path.clone()).unwrap();
        for i in 0..50 {
            saver.save(&canvas, vec![rect(&format!("a{}", i % 10))]);
        }
        saver.save_camera(&canvas, Camera { pan_x: 1.0, pan_y: 2.0, zoom: 3.0 });
        saver.flush();
        let s = Store::open(&path).unwrap();
        assert_eq!(s.load_elements(&canvas).unwrap().len(), 50);
        assert_eq!(s.canvas_info(&canvas).unwrap().camera.unwrap().zoom, 3.0);
    }
}
