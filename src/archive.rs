//! Local restore points and portable backups. Preview and validate foreign data
//! before committing assets and state in a single SQLite transaction.
use crate::{
    model::*,
    store::{Assets, Store},
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{BufReader, BufWriter, Read, Write},
    path::Path,
    time::SystemTime,
};
const MAGIC: &[u8; 8] = b"UWB1\x0D\x0A\x1A\x0A";
const MB: usize = 1024 * 1024;
fn unique_id() -> Result<u128> {
    Ok(SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)?
        .as_nanos())
}
pub fn atomic(path: &Path, f: impl FnOnce(&mut BufWriter<File>) -> Result<()>) -> Result<()> {
    let tmp = path.with_file_name(format!(".uw-{}-{}.tmp", std::process::id(), unique_id()?));
    let file = File::create_new(&tmp)?;
    let write = || -> Result<()> {
        let mut q = BufWriter::new(file);
        f(&mut q)?;
        q.flush()?;
        q.get_ref().sync_all()?;
        drop(q);
        fs::rename(&tmp, path)
            .context("无法保存文件，请检查写入权限，或关闭正在使用该文件的程序")?;
        Ok(())
    };
    let result = write();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
pub fn write_all(path: &Path, b: &[u8]) -> Result<()> {
    atomic(path, |w| Ok(w.write_all(b)?))
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Saved(i64),
    Auto(i64),
}
#[derive(Clone)]
pub struct Entry {
    pub key: Key,
    pub title: String,
    pub stamp: String,
    pub bytes: usize,
}
pub struct Preview {
    pub state: Workspace,
    pub files: Assets,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Scope {
    Project(usize),
    Library,
    All,
}
#[derive(Serialize, Deserialize)]
struct FileRecord {
    key: String,
    length: usize,
    crc: u32,
}
#[derive(Serialize, Deserialize)]
struct Header {
    version: String,
    state: Workspace,
    files: Vec<FileRecord>,
}
fn models(w: &Workspace) -> impl Iterator<Item = &Robot> {
    w.projects.iter().map(|p| &p.robot).chain(&w.library.robots)
}
fn linked(w: &Workspace) -> BTreeSet<&str> {
    models(w)
        .map(|r| r.asset.as_str())
        .filter(|k| !matches!(*k, "ARV500" | "ARV620"))
        .collect()
}
fn validate(w: &Workspace, owned: &Assets, extra: &Assets, geometry: bool) -> Result<()> {
    w.validate()?;
    for key in linked(w) {
        let m = owned
            .get(key)
            .or_else(|| extra.get(key))
            .context("缺少工程关联的自定义模型")?;
        if geometry {
            let extent = crate::mesh::read_hull(m, None)?.size() * 1000.;
            ensure!(
                extent.min_element() >= 10. && extent.max_element() <= 100000.,
                "机身文件的原始尺寸不符合导入要求"
            );
        }
    }
    Ok(())
}
fn read_exact<const N: usize>(r: &mut impl Read) -> Result<[u8; N]> {
    let mut bytes = [0; N];
    r.read_exact(&mut bytes)?;
    Ok(bytes)
}
impl Preview {
    pub fn from_file(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let total = file.metadata()?.len();
        ensure!(
            (20..=2 * 1024 * 1024 * 1024u64).contains(&total),
            "备份过大或文件不完整"
        );
        let mut r = BufReader::new(file);
        ensure!(&read_exact(&mut r)? == MAGIC, "请选择 .uwbak 工作区备份");
        let n = u64::from_le_bytes(read_exact(&mut r)?) as usize;
        ensure!(
            n <= 256 * MB && 20 + n <= total as usize,
            "备份清单尺寸不符"
        );
        let crc = u32::from_le_bytes(read_exact(&mut r)?);
        let mut data = vec![0; n];
        r.read_exact(&mut data)?;
        ensure!(
            crc32fast::hash(&data) == crc,
            "备份清单校验失败，未更改工作区"
        );
        let h: Header = serde_json::from_slice(&data)?;
        drop(data);
        let need = linked(&h.state);
        ensure!(h.files.len() == need.len(), "模型清单与工作区不对应");
        let mut files = Assets::new();
        let mut remaining = total as usize - 20 - n;
        for item in h.files {
            ensure!(
                need.contains(item.key.as_str())
                    && !files.contains_key(&item.key)
                    && item.length <= 100 * MB
                    && item.length <= remaining,
                "备份包含重复、缺失或过大的模型"
            );
            let mut b = vec![0; item.length];
            r.read_exact(&mut b)?;
            ensure!(crc32fast::hash(&b) == item.crc, "模型校验失败，未导入");
            files.insert(item.key, b);
            remaining -= item.length;
        }
        ensure!(remaining == 0, "备份包含多余数据");
        validate(&h.state, &files, &Assets::new(), true)?;
        Ok(Self {
            state: h.state,
            files,
        })
    }
}
fn fresh_name(wanted: &str, used: impl Iterator<Item = String>) -> String {
    let names: BTreeSet<_> = used.collect();
    if !names.contains(wanted) {
        return wanted.to_owned();
    }
    let mut attempt = format!("{wanted} · 恢复");
    for i in 2.. {
        if !names.contains(&attempt) {
            break;
        }
        attempt = format!("{wanted} · 恢复 {i}");
    }
    attempt
}
fn merge_library(a: &mut Library, b: &Library) -> usize {
    let mut count = 0;
    macro_rules! merge {
        ($part:ident) => {
            for item in &b.$part {
                if a.$part.contains(item) {
                    continue;
                }
                let mut next = item.clone();
                next.name = fresh_name(&item.name, a.$part.iter().map(|x| x.name.clone()));
                a.$part.push(next);
                count += 1;
            }
        };
    }
    merge!(robots);
    merge!(cameras);
    merge!(lights);
    count
}
impl Store {
    pub fn load_safe(&self) -> Result<(Workspace, Option<String>)> {
        let seq: i64 =
            self.db
                .query_row("SELECT COALESCE(MAX(seq),0) FROM snapshots", [], |r| {
                    r.get(0)
                })?;
        self.last_seq.set(Some(seq));
        if seq == 0 {
            return Ok((
                Workspace {
                    projects: vec![crate::samples::reference()?],
                    ..Workspace::default()
                },
                None,
            ));
        }
        let mut first_error = None;
        for (sql, manual) in [
            ("SELECT seq,data FROM snapshots ORDER BY seq DESC", false),
            ("SELECT seq,data FROM bookmarks ORDER BY seq DESC", true),
        ] {
            let mut q = self.db.prepare(sql)?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let k: i64 = r.get(0)?;
                let result = (|| -> Result<Workspace> {
                    let text: String = r.get(1)?;
                    let state: Workspace = serde_json::from_str(&text)?;
                    validate(&state, &self.assets, &Assets::new(), true)?;
                    Ok(state)
                })();
                match result {
                    Ok(state) => {
                        let name = if manual {
                            "命名版本"
                        } else {
                            "自动保存"
                        };
                        let msg=first_error.map(|_:String|format!("最新保存记录损坏，已恢复{name} #{k}。请在「历史与备份」核对并另存备份。"));
                        return Ok((state, msg));
                    }
                    Err(e) => {
                        first_error.get_or_insert(e.to_string());
                    }
                }
            }
        }
        bail!(
            "无法读取本地保存记录，原数据库保持不变。{}。可在独立数据目录导入 .uwbak 备份",
            first_error.unwrap_or_default()
        )
    }
    pub(crate) fn save_full(&mut self, w: &Workspace, new: Assets) -> Result<()> {
        validate(w, &self.assets, &new, false)?;
        let data = serde_json::to_string(w)?;
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let latest: i64 = tx.query_row("SELECT COALESCE(MAX(seq),0) FROM snapshots", [], |r| {
            r.get(0)
        })?;
        ensure!(
            self.last_seq.get().is_none_or(|id| id == latest),
            "另一窗口已保存新版本，请先导出备份再重新打开，避免覆盖"
        );
        for (k, b) in &new {
            tx.execute("INSERT INTO assets(id,glb) VALUES (?1,?2)", params![k, b])?;
        }
        tx.execute("INSERT INTO snapshots(data) VALUES (?1)", params![data])?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "DELETE FROM snapshots WHERE seq < (SELECT MAX(seq)-15 FROM snapshots)",
            [],
        )?;
        tx.commit()?;
        self.assets.extend(new);
        self.last_seq.set(Some(id));
        Ok(())
    }
    pub fn checkpoints(&self) -> Result<Vec<Entry>> {
        let mut stmt=self.db.prepare("SELECT 1,seq,title,datetime(stamp,'localtime'),length(CAST(data AS BLOB)) FROM bookmarks UNION ALL SELECT 0,seq,'自动保存',datetime(stamp,'localtime'),length(CAST(data AS BLOB)) FROM snapshots ORDER BY 1 DESC,2 DESC")?;
        Ok(stmt
            .query_map([], |r| {
                let id = r.get(1)?;
                Ok(Entry {
                    key: if r.get::<_, bool>(0)? {
                        Key::Saved(id)
                    } else {
                        Key::Auto(id)
                    },
                    title: r.get(2)?,
                    stamp: r.get(3)?,
                    bytes: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }
    pub fn create_mark(&self, w: &Workspace, title: &str) -> Result<Key> {
        validate(w, &self.assets, &Assets::new(), false)?;
        let title = title.trim();
        ensure!(
            (1..=80).contains(&title.chars().count()),
            "请输入 1 至 80 个字符的版本名称"
        );
        self.db.execute(
            "INSERT INTO bookmarks(title,data) VALUES(?1,?2)",
            params![title, serde_json::to_string(w)?],
        )?;
        Ok(Key::Saved(self.db.last_insert_rowid()))
    }
    pub fn drop_mark(&self, key: Key) -> Result<()> {
        if let Key::Saved(i) = key {
            ensure!(
                self.db.execute("DELETE FROM bookmarks WHERE seq=?1", [i])? == 1,
                "版本已不存在"
            );
        } else {
            bail!("仅可移除命名版本");
        }
        Ok(())
    }
    pub fn preview_mark(&self, key: Key) -> Result<Preview> {
        let (sql, i) = match key {
            Key::Saved(k) => ("SELECT data FROM bookmarks WHERE seq=?1", k),
            Key::Auto(k) => ("SELECT data FROM snapshots WHERE seq=?1", k),
        };
        let raw: String = self
            .db
            .query_row(sql, [i], |r| r.get(0))
            .optional()?
            .context("版本已过期")?;
        let state = serde_json::from_str(&raw)?;
        validate(&state, &self.assets, &Assets::new(), false)?;
        Ok(Preview {
            state,
            files: Assets::new(),
        })
    }
    pub fn backup(&self, w: &Workspace, path: &Path) -> Result<()> {
        validate(w, &self.assets, &Assets::new(), true)?;
        let mut files = vec![];
        let mut payload = 0;
        for k in linked(w) {
            let b = &self.assets[k];
            ensure!(b.len() <= 100 * MB, "自定义模型过大");
            files.push(FileRecord {
                key: k.to_owned(),
                length: b.len(),
                crc: crc32fast::hash(b),
            });
            payload += b.len();
        }
        let h = Header {
            state: w.clone(),
            files,
            version: env!("CARGO_PKG_VERSION").into(),
        };
        let meta = serde_json::to_vec(&h)?;
        ensure!(
            meta.len() <= 256 * MB && meta.len() + 20 + payload <= 2048 * MB,
            "工作区超出备份大小限制，请分别导出工程"
        );
        atomic(path, |out| {
            out.write_all(MAGIC)?;
            out.write_all(&(meta.len() as u64).to_le_bytes())?;
            out.write_all(&crc32fast::hash(&meta).to_le_bytes())?;
            out.write_all(&meta)?;
            for item in &h.files {
                out.write_all(&self.assets[&item.key])?;
            }
            Ok(())
        })
    }
    pub fn merge(
        &mut self,
        current: &Workspace,
        pack: &Preview,
        scope: Scope,
    ) -> Result<(Workspace, String)> {
        validate(&pack.state, &pack.files, &self.assets, true)?;
        let mut incoming = pack.state.clone();
        let mut extra = Assets::new();
        let mut aliases = BTreeMap::new();
        let mut needed = BTreeSet::new();
        for (i, p) in incoming.projects.iter().enumerate() {
            if scope == Scope::All || scope == Scope::Project(i) {
                needed.insert(p.robot.asset.clone());
            }
        }
        if !matches!(scope, Scope::Project(_)) {
            needed.extend(incoming.library.robots.iter().map(|r| r.asset.clone()));
        }
        for (k, b) in pack.files.iter().filter(|(k, _)| needed.contains(*k)) {
            let same = self
                .assets
                .iter()
                .chain(extra.iter())
                .find_map(|(id, v)| (v == b).then(|| id.clone()));
            let next = if let Some(id) = same {
                id
            } else {
                let new = format!("glb-{}-{}", unique_id()?, extra.len());
                extra.insert(new.clone(), b.clone());
                new
            };
            aliases.insert(k.clone(), next);
        }
        for robot in incoming
            .projects
            .iter_mut()
            .map(|p| &mut p.robot)
            .chain(&mut incoming.library.robots)
        {
            if let Some(dest) = aliases.get(&robot.asset) {
                robot.asset = dest.clone();
            }
        }
        let mut out = current.clone();
        let (mut count, mut models) = (0, 0);
        if scope != Scope::Library {
            for (i, p) in incoming.projects.into_iter().enumerate() {
                if scope != Scope::All && scope != Scope::Project(i) {
                    continue;
                }
                let mut p = p;
                p.name = fresh_name(&p.name, out.projects.iter().map(|s| s.name.clone()));
                if count == 0 || i == incoming.active {
                    out.active = out.projects.len();
                }
                out.projects.push(p);
                count += 1;
            }
            ensure!(count > 0, "请选择要恢复的工程");
        }
        if !matches!(scope, Scope::Project(_)) {
            models = merge_library(&mut out.library, &incoming.library);
        }
        ensure!(models + count > 0, "全部型号均已存在，设备库未改变");
        self.save_full(&out, extra)?;
        Ok((
            out,
            format!("已导入 {count} 个工程、{models} 个设备型号，原有数据保留"),
        ))
    }
}
