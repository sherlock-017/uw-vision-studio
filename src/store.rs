//! The catalog is a collection of templates. Each plan owns a copy of its equipment.
use crate::model::*;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub type Assets = BTreeMap<String, Vec<u8>>;
pub fn data_dir() -> PathBuf {
    if let Some(dir) =
        std::env::var_os("UW_VISION_HOME").or_else(|| std::env::var_os("ARV_DATA_DIR"))
    {
        return dir.into();
    }
    directories::ProjectDirs::from("", "UW Vision", "UW Vision Studio")
        .map(|p| p.data_local_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("UW-Vision-data"))
}
pub struct Store {
    pub(crate) db: Connection,
    pub(crate) last_seq: std::cell::Cell<Option<i64>>,
    pub assets: Assets,
}
impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        Self::init(Connection::open(dir.join("studio.sqlite3"))?)
    }
    /// Copy the last committed workspace only when the new installation is
    /// empty. In particular never copy a live SQLite main file without its WAL.
    pub fn migrate_previous(&mut self, old: &Path) -> Result<bool> {
        let count: i64 = self
            .db
            .query_row("SELECT COUNT(*) FROM snapshots", [], |r| r.get(0))?;
        if count != 0 || !self.assets.is_empty() || !old.is_file() {
            return Ok(false);
        }
        let mut source =
            Connection::open_with_flags(old, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let snap = source.transaction()?;
        let raw: Option<String> = snap
            .query_row(
                "SELECT data FROM snapshots ORDER BY seq DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let Some(raw) = raw else { return Ok(false) };
        let state: Workspace = serde_json::from_str(&raw)?;
        state.validate()?;
        let mut assets = Assets::new();
        {
            let mut statement = snap.prepare("SELECT id,glb FROM assets")?;
            for record in statement.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
            })? {
                let (k, b) = record?;
                assets.insert(k, b);
            }
        }
        for r in state
            .projects
            .iter()
            .map(|p| &p.robot)
            .chain(state.library.robots.iter())
        {
            r.bytes(&assets)?;
        }
        let tx = self.db.transaction()?;
        for (k, b) in &assets {
            tx.execute("INSERT INTO assets(id,glb) VALUES (?1,?2)", params![k, b])?;
        }
        tx.execute("INSERT INTO snapshots(data) VALUES (?1)", params![raw])?;
        tx.commit()?;
        self.assets = assets;
        Ok(true)
    }
    pub fn open_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }
    fn init(db: Connection) -> Result<Self> {
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=3000;
   CREATE TABLE IF NOT EXISTS snapshots(seq INTEGER PRIMARY KEY,stamp TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,data TEXT NOT NULL);
   CREATE TABLE IF NOT EXISTS bookmarks(seq INTEGER PRIMARY KEY AUTOINCREMENT,stamp TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,title TEXT NOT NULL,data TEXT NOT NULL);
   CREATE TABLE IF NOT EXISTS assets(id TEXT PRIMARY KEY,glb BLOB NOT NULL);
   CREATE TABLE IF NOT EXISTS preferences(name TEXT PRIMARY KEY,value INTEGER NOT NULL);")?;
        let mut assets = Assets::new();
        {
            let mut stmt = db.prepare("SELECT id,glb FROM assets")?;
            for row in stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
            })? {
                let (k, v) = row?;
                assets.insert(k, v);
            }
        }
        Ok(Self {
            db,
            assets,
            last_seq: Default::default(),
        })
    }
    pub fn splits(&self) -> [f32; 3] {
        std::array::from_fn(|i| {
            self.db
                .query_row(
                    "SELECT value FROM preferences WHERE name=?1",
                    [format!("split_{i}")],
                    |row| row.get::<_, i32>(0),
                )
                .ok()
                .filter(|x| (120..=550).contains(x))
                .unwrap_or(0) as f32
        })
    }
    pub fn set_split(&self, i: usize, v: f32) -> Result<()> {
        ensure!(i < 3 && v.is_finite(), "无效的窗格尺寸");
        self.db.execute(
            "INSERT OR REPLACE INTO preferences(name,value) VALUES (?1,?2)",
            rusqlite::params![format!("split_{i}"), v as i32],
        )?;
        Ok(())
    }
    pub fn preferred_quality(&self) -> Option<usize> {
        self.db
            .query_row(
                "SELECT value FROM preferences WHERE name='quality'",
                [],
                |row| row.get::<_, usize>(0),
            )
            .ok()
            .filter(|&id| id < crate::gpu::QUALITY.len())
    }
    pub fn save_quality(&self, id: usize) -> Result<()> {
        ensure!(id < crate::gpu::QUALITY.len(), "无效的仿真画质");
        self.db.execute(
            "INSERT OR REPLACE INTO preferences(name,value) VALUES ('quality',?1)",
            [id],
        )?;
        Ok(())
    }
    #[cfg(test)]
    pub fn load(&self) -> Result<Workspace> {
        self.load_safe().map(|t| t.0)
    }
    pub fn save(&mut self, w: &Workspace) -> Result<()> {
        self.save_full(w, Assets::new())
    }
    pub fn add_model(&mut self, b: Vec<u8>, name: String) -> Result<Robot> {
        let size = crate::mesh::read_hull(&b, None)?.size() * 1000.;
        ensure!(
            size.min_element() >= 10. && size.max_element() <= 100000.,
            "模型应以米为单位，整机各轴应在 0.01 至 100 m 之间"
        );
        // Projects and recordings are portable. Reopening one must not
        // append another copy of the same mesh to the workstation each time.
        if let Some((id, _)) = self.assets.iter().find(|(_, data)| **data == b) {
            return Ok(Robot {
                name,
                mm: size.to_array(),
                asset: id.clone(),
            });
        }
        let id = format!(
            "glb-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        );
        self.db.execute(
            "INSERT INTO assets(id,glb) VALUES (?1, ?2)",
            params![&id, &b],
        )?;
        self.assets.insert(id.clone(), b);
        Ok(Robot {
            name,
            mm: size.to_array(),
            asset: id,
        })
    }
    pub fn export(&self, proj: &Project, path: &Path) -> Result<()> {
        // Refuse a broken link before opening or replacing the destination.
        proj.robot.bytes(&self.assets)?;
        let json = serde_json::to_vec_pretty(proj)?;
        let mut out = if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("uwv"))
        {
            b"UWV1"
        } else {
            b"ARV1"
        }
        .to_vec();
        out.extend_from_slice(&(json.len() as u64).to_le_bytes());
        out.extend(json);
        if let Some(bytes) = self.assets.get(&proj.robot.asset) {
            out.extend(bytes)
        }
        ensure!(
            out.len() < 100 * 1024 * 1024,
            "工程超出 100 MB 读取限制，请精简工程或使用整库备份"
        );
        crate::archive::write_all(path, &out).context("写入工程文件失败")
    }
    pub fn import(&mut self, path: &Path) -> Result<Project> {
        let raw = read_limited(path)?;
        ensure!(
            (raw.starts_with(b"ARV1") || raw.starts_with(b"UWV1")) && raw.len() >= 12,
            "文件类型错误"
        );
        let n = u64::from_le_bytes(raw[4..12].try_into()?) as usize;
        ensure!(n <= raw.len() - 12, "工程文件不完整");
        let mut p: Project = serde_json::from_slice(&raw[12..12 + n])?;
        p.validate()?;
        let embedded = raw.len() > 12 + n;
        let builtin = matches!(p.robot.asset.as_str(), "ARV500" | "ARV620");
        ensure!(
            builtin || embedded,
            "工程缺少自定义机身文件，请检查传输是否完整"
        );
        ensure!(!builtin || !embedded, "内置机身工程含多余数据");
        if embedded {
            let model = self.add_model(raw[12 + n..].to_vec(), p.robot.name.clone())?;
            p.robot.asset = model.asset;
        }
        p.robot.bytes(&self.assets)?;
        Ok(p)
    }
}
pub fn read_limited(path: &Path) -> Result<Vec<u8>> {
    ensure!(
        path.metadata()?.len() < 100 * 1024 * 1024,
        "文件过大，请简化至 100 MB 以内"
    );
    Ok(fs::read(path)?)
}
pub fn csv(plan: &Plan, path: &Path) -> Result<()> {
    let mut out = vec![0xef, 0xbb, 0xbf];
    let mut w = csv::Writer::from_writer(&mut out);
    w.write_record([
        "编号",
        "名称",
        "型号",
        "基准",
        "X mm",
        "Y mm",
        "Z mm",
        "左偏航 °",
        "下俯 °",
        "滚转 °",
        "工作状态",
        "估算功率 W 或标称水平视场 °",
        "标称垂直视场 °",
        "用途",
        "外径 mm",
        "壳长 mm",
        "距后端光心 mm",
        "光心依据",
        "光心 X mm",
        "光心 Y mm",
        "光心 Z mm",
        "镜头或配光",
        "灯具调光 %",
        "灯光束角 °",
    ])?;
    for u in &plan.units {
        let [x, y, z] = u.pose.xyz.map(|v| v.to_string());
        let [a, b, c] = u.pose.angles.map(|v| v.to_string());
        let cam = &u.camera;
        let [px, py, pz] = (u.optic(1.).pos * 1000.)
            .to_array()
            .map(|v| format!("{v:.2}"));
        w.write_record([
            safe(&u.id),
            safe(&u.label),
            safe(&cam.name),
            "后端面中心".into(),
            x,
            y,
            z,
            a,
            b,
            c,
            u.enabled.to_string(),
            cam.water_fov()[0].to_string(),
            cam.water_fov()[1].to_string(),
            if u.main { "独立主视" } else { "环视" }.into(),
            cam.diameter.to_string(),
            cam.length.to_string(),
            cam.optical_offset().to_string(),
            if cam.optical_mm.is_some() {
                "指定"
            } else {
                "前窗估算"
            }
            .into(),
            px,
            py,
            pz,
            if cam.port.is_some() {
                "平窗折射估算"
            } else if cam.calibration.is_some() {
                "鱼眼标定"
            } else if cam.equidistant {
                "等距近似"
            } else {
                "矩形近似"
            }
            .into(),
            String::new(),
            String::new(),
        ])?;
    }
    for l in &plan.lamps {
        let [x, y, z] = l.pose.xyz.map(|v| v.to_string());
        let [a, b, c] = l.pose.angles.map(|v| v.to_string());
        w.write_record([
            safe(&l.id),
            safe(&l.label),
            safe(&l.light.name),
            "出光面中心".into(),
            x,
            y,
            z,
            a,
            b,
            c,
            (l.power > 0.).to_string(),
            format!("{:.2}", l.light.watts * l.power),
            String::new(),
            "补光".into(),
            l.light.diameter.to_string(),
            l.light.length.to_string(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            "圆锥近似".into(),
            format!("{:.1}", l.power * 100.),
            l.light.beam.to_string(),
        ])?;
    }
    w.flush()?;
    drop(w);
    crate::archive::write_all(path, &out)?;
    Ok(())
}
fn safe(s: &str) -> String {
    if s.trim_start().starts_with(['=', '+', '-', '@']) {
        format!("'{s}")
    } else {
        s.to_string()
    }
}
