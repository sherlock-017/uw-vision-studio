use crate::{archive::*, model::*, store::Store};
use anyhow::Result;
use std::{fs, path::PathBuf, time::SystemTime};
fn case_dir() -> Result<PathBuf> {
    let f = std::env::temp_dir().join(format!(
        "uw-check-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&f)?;
    Ok(f)
}
#[test]
fn restore_is_additive_and_pinned_versions_survive_rotation() -> Result<()> {
    let mut s = Store::open_memory()?;
    let mut w = Workspace::default();
    let original = w.clone();
    let mark = s.create_mark(&w, "before")?;
    assert!(s.create_mark(&w, "  ").is_err());
    for i in 1..=22 {
        w.project_mut().name = format!("修改 {i}");
        s.save(&w)?;
    }
    let entries = s.checkpoints()?;
    assert_eq!(
        entries
            .iter()
            .filter(|e| matches!(e.key, Key::Auto(_)))
            .count(),
        16
    );
    let preview = s.preview_mark(mark)?;
    assert_eq!(preview.state, original);
    let (a, _) = s.merge(&original, &preview, Scope::Project(0))?;
    assert_eq!(a.projects.len(), 2);
    assert_eq!(a.projects[0], original.projects[0]);
    assert_ne!(a.projects[1].name, a.projects[0].name);
    assert_eq!(s.load()?, a);
    assert!(s.merge(&a, &preview, Scope::Library).is_err());
    assert!(s.drop_mark(Key::Auto(15)).is_err());
    s.drop_mark(mark)?;
    assert!(s.preview_mark(mark).is_err());
    Ok(())
}
#[test]
fn corrupted_autosave_falls_back_without_overwriting_the_row() -> Result<()> {
    let mut s = Store::open_memory()?;
    let w = Workspace::default();
    s.save(&w)?;
    s.db.execute("INSERT INTO snapshots(data) VALUES('{')", [])?;
    let (loaded, msg) = s.load_safe()?;
    assert!(msg.is_some());
    assert_eq!(loaded, w);
    assert_eq!(s.checkpoints()?.len(), 2);
    let bad = s.checkpoints()?[0].key;
    assert!(s.preview_mark(bad).is_err());
    s.save(&loaded)?;
    assert!(s.load_safe()?.1.is_none());
    Ok(())
}
#[test]
fn simultaneous_editors_cannot_overwrite_each_other() -> Result<()> {
    let dir = case_dir()?;
    let mut a = Store::open(&dir)?;
    let mut b = Store::open(&dir)?;
    let mut w = a.load()?;
    let mut other = b.load()?;
    w.project_mut().name = "第一个窗口".into();
    a.save(&w)?;
    other.project_mut().name = "第二个窗口".into();
    assert!(b.save(&other).is_err());
    assert_eq!(a.load()?, w);
    b.backup(&other, &dir.join("retry.uwbak"))?;
    assert_eq!(Preview::from_file(&dir.join("retry.uwbak"))?.state, other);
    Ok(())
}
#[test]
fn portable_backup_includes_library_assets_and_detects_truncation() -> Result<()> {
    let mut s = Store::open_memory()?;
    let dir = case_dir()?;
    let path = dir.join("共享.uwbak");
    let mut w = Workspace::default();
    let custom = s.add_model(STD_MODEL.to_vec(), "外部机身".into())?;
    w.library.robots.push(custom.clone());
    w.project_mut().robot = custom;
    w.library.cameras[0].fov[0] = 115.;
    s.backup(&w, &path)?;
    let read = Preview::from_file(&path)?;
    assert_eq!(read.state, w);
    assert_eq!(read.files.len(), 1);
    let mut next = Store::open_memory()?;
    let current = Workspace::default();
    let (merged, _) = next.merge(&current, &read, Scope::All)?;
    assert_eq!(merged.projects.len(), 2);
    assert_eq!(merged.library.cameras.len(), 3);
    assert_ne!(
        merged.library.cameras[0].name,
        merged.library.cameras[2].name
    );
    assert_eq!(merged.library.cameras[2].fov[0], 115.);
    assert_eq!(merged.project().robot.bytes(&next.assets)?, STD_MODEL);
    assert_eq!(next.load()?, merged);
    let mut raw = fs::read(&path)?;
    let len = raw.len();
    raw[len - 1] ^= 1;
    fs::write(&path, &raw)?;
    assert!(Preview::from_file(&path).is_err());
    raw.truncate(len - 400);
    fs::write(&path, &raw)?;
    assert!(Preview::from_file(&path).is_err());
    assert_eq!(next.load()?, merged);
    Ok(())
}
#[test]
fn failed_export_leaves_existing_file_untouched() -> Result<()> {
    let dir = case_dir()?;
    let path = dir.join("校验.uwv");
    write_all(&path, b"keep")?;
    let res = atomic(&path, |out| {
        use std::io::Write;
        out.write_all(b"new")?;
        anyhow::bail!("interrupted")
    });
    assert!(res.is_err());
    assert_eq!(fs::read(path)?, b"keep");
    assert_eq!(fs::read_dir(dir)?.count(), 1);
    Ok(())
}

#[test]
fn reopening_projects_deduplicates_models_and_rejects_a_missing_attachment() -> Result<()> {
    let dir = case_dir()?;
    let path = dir.join("带机身.uwv");
    let mut s = Store::open_memory()?;
    let mut w = Workspace::default();
    w.project_mut().robot = s.add_model(STD_MODEL.to_vec(), "任意别名".into())?;
    s.export(w.project(), &path)?;
    let bytes = fs::read(&path)?;
    let mut other = Store::open_memory()?;
    assert!(other.export(w.project(), &path).is_err());
    assert_eq!(fs::read(&path)?, bytes);
    let first = other.import(&path)?;
    let second = other.import(&path)?;
    assert_eq!(first, second);
    assert_eq!(other.assets.len(), 1);
    assert_eq!(
        other
            .add_model(STD_MODEL.to_vec(), "同一模型".into())?
            .asset,
        first.robot.asset
    );
    let end = 12 + u64::from_le_bytes(bytes[4..12].try_into()?) as usize;
    fs::write(&path, &bytes[..end])?;
    // Even the source workstation has a matching asset id. It must never
    // silently fill in a missing model from the local database.
    assert!(s.import(&path).is_err());
    assert!(other.import(&path).is_err());
    s.export(Workspace::default().project(), &path)?;
    let mut bad = fs::read(&path)?;
    bad.extend_from_slice(STD_MODEL);
    fs::write(&path, bad)?;
    assert!(other.import(&path).is_err());
    assert_eq!(other.assets.len(), 1);
    Ok(())
}
