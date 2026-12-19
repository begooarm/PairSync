use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs::{self, File, Metadata},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};
use tempfile::{Builder, TempDir};

const EXCLUDED: [&str; 5] = ["node_modules", ".venv", "__pycache__", "dist", "build"];
const TMP: &str = ".pairsync-stage-";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Stamp {
    pub size: u64,
    pub ticks: u64,
    pub hash: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Snapshot {
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub dirs: BTreeSet<String>,
    pub files: BTreeMap<String, Stamp>,
    pub git: bool,
    pub git_dirs: BTreeSet<String>,
}
#[derive(Clone, Debug)]
pub struct Change {
    pub path: String,
    pub from_host: bool,
    pub unique: bool,
    pub size: u64,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Choice {
    pub discard: BTreeSet<String>,
    pub git_from_host: Option<bool>,
}
#[derive(Clone)]
pub struct Plan {
    pub changes: Vec<Change>,
    pub same: usize,
    pub git_sizes: [Option<u64>; 2],
}
impl Plan {
    pub fn summary(&self, c: &Choice) -> (usize, u64) {
        let mut bytes = self
            .changes
            .iter()
            .filter(|x| !c.discard.contains(&x.path))
            .map(|x| x.size)
            .sum::<u64>();
        if let Some(h) = c.git_from_host {
            bytes += self.git_sizes[usize::from(!h)].unwrap_or_default()
        }
        (self.changes.len() - c.discard.len(), bytes)
    }
}

fn reserved(s: &str) -> bool {
    let base = s.split('.').next().unwrap().trim_end().to_ascii_uppercase();
    matches!(
        base.as_str(),
        "CON" | "PRN" | "NUL" | "AUX" | "CONIN$" | "CONOUT$"
    ) || (base.starts_with("COM") || base.starts_with("LPT"))
        && base[3..].chars().count() == 1
        && base.ends_with([
            '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '¹', '²', '³',
        ])
}
fn component(s: &str) -> Result<()> {
    ensure!(
        !s.is_empty()
            && !s.ends_with([' ', '.'])
            && !s.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
            && !s.chars().any(char::is_control)
            && !reserved(s),
        "Недопустимое имя файла: {s}"
    );
    Ok(())
}
fn skip(s: &str) -> bool {
    EXCLUDED.contains(&s) || s.starts_with(TMP)
}
fn safe_meta(p: &Path) -> Result<Metadata> {
    let m = fs::symlink_metadata(p).with_context(|| format!("Нет доступа к {}", p.display()))?;
    ensure!(
        m.file_attributes() & 0x400 == 0,
        "Ссылка или точка подключения: {}",
        p.display()
    );
    Ok(m)
}
fn stamp(p: &Path, m: &Metadata) -> Result<Stamp> {
    ensure!(m.is_file(), "Ожидался файл: {}", p.display());
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(File::open(p)?)?;
    Ok(Stamp {
        size: m.len(),
        ticks: m.last_write_time(),
        hash: hasher.finalize().to_string(),
    })
}
pub fn scan(root: &Path, with_git: bool) -> Result<Snapshot> {
    Ok(scan_tree(root, with_git, false)?.0)
}
pub fn scan_full(root: &Path) -> Result<Snapshot> {
    Ok(scan_mirror(root)?.0)
}
pub fn scan_mirror(root: &Path) -> Result<(Snapshot, Vec<String>)> {
    scan_tree(root, false, true)
}
fn scan_tree(root: &Path, with_git: bool, full: bool) -> Result<(Snapshot, Vec<String>)> {
    let mut excluded = Vec::new();
    ensure!(
        root.is_absolute() && root.parent().is_some() && safe_meta(root)?.is_dir(),
        "Выбери локальную папку проекта"
    );
    ensure!(
        !root
            .file_name()
            .unwrap_or_default()
            .eq_ignore_ascii_case(".git"),
        "Выбери папку проекта целиком"
    );
    let mut snap = Snapshot {
        dirs: BTreeSet::new(),
        files: BTreeMap::new(),
        git: false,
        git_dirs: BTreeSet::new(),
    };
    let mut stack = vec![String::new()];
    while let Some(rel) = stack.pop() {
        let dir = root.join(&rel);
        safe_meta(&dir)?;
        for entry in
            fs::read_dir(&dir).with_context(|| format!("Не удалось прочитать {}", dir.display()))?
        {
            let entry = entry?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("Имя файла не в Unicode"))?;
            let lower = name.to_ascii_lowercase();
            let git = rel == ".git" || rel.starts_with(".git/");
            if full && (lower == ".git" || skip(&lower)) {
                excluded.push(if rel.is_empty() {
                    name
                } else {
                    format!("{rel}/{name}")
                });
                continue;
            }
            if !git {
                if lower == ".git" {
                    if !rel.is_empty() || !with_git {
                        continue;
                    }
                    ensure!(
                        name == ".git" && safe_meta(&entry.path())?.is_dir(),
                        "Перенос .git поддерживается только для обычного репозитория"
                    );
                    snap.git = true;
                } else if skip(&lower) {
                    continue;
                }
            } else {
                ensure!(
                    !lower.ends_with(".lock"),
                    "Git занят. Заверши операции Git и повтори сравнение"
                )
            }
            component(&name)?;
            let path = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            let m = safe_meta(&entry.path())?;
            if m.is_dir() {
                if full {
                    snap.dirs.insert(path.clone());
                } else if git {
                    snap.git_dirs.insert(path.clone());
                }
                stack.push(path)
            } else {
                snap.files.insert(path, stamp(&entry.path(), &m)?);
            }
        }
    }
    Ok((snap, excluded))
}
fn validate(s: &Snapshot, names: &mut HashMap<String, (String, bool)>) -> Result<Option<u64>> {
    ensure!(s.dirs.is_empty(), "Неверный режим сравнения");
    let mut git_size = 0;
    let mut total = 0u64;
    for path in &s.git_dirs {
        ensure!(
            s.git && path.starts_with(".git/"),
            "Недопустимый каталог Git"
        );
        for part in path.split('/') {
            component(part)?;
        }
    }
    for (p, m) in &s.files {
        ensure!(
            m.hash.len() == 64 && m.size <= i64::MAX as u64,
            "Ошибочные данные файла"
        );
        total = total
            .checked_add(m.size)
            .context("Слишком большой объём данных")?;
        ensure!(total <= i64::MAX as u64, "Слишком большой объём данных");
        let git = p.starts_with(".git/");
        ensure!(!git || s.git, "Неожиданный .git");
        if git {
            git_size += m.size
        }
        let mut prefix = String::new();
        for part in p.split('/') {
            component(part)?;
            let lower = part.to_ascii_lowercase();
            ensure!(
                git || (!skip(&lower) && lower != ".git"),
                "Исключённый путь: {p}"
            );
            if !prefix.is_empty() {
                prefix.push('/')
            }
            prefix.push_str(part);
            let record = (prefix.clone(), &prefix == p);
            ensure!(
                names
                    .entry(prefix.to_lowercase())
                    .or_insert_with(|| record.clone())
                    == &record,
                "Конфликт имён или типов: {p}"
            );
        }
    }
    Ok(s.git.then_some(git_size))
}
pub fn compare(a: &Snapshot, b: &Snapshot) -> Result<Plan> {
    let mut names = HashMap::new();
    let git_sizes = [validate(a, &mut names)?, validate(b, &mut names)?];
    let mut changes = vec![];
    let mut same = 0;
    for p in a
        .files
        .keys()
        .chain(b.files.keys())
        .collect::<BTreeSet<_>>()
    {
        if p.starts_with(".git/") {
            continue;
        }
        let (from_host, unique, size) = match (a.files.get(p), b.files.get(p)) {
            (Some(x), Some(y)) if x.ticks == y.ticks => {
                same += 1;
                continue;
            }
            (Some(x), Some(y)) => {
                let h = x.ticks > y.ticks;
                (h, false, if h { x.size } else { y.size })
            }
            (Some(x), None) => (true, true, x.size),
            (None, Some(y)) => (false, true, y.size),
            _ => unreachable!(),
        };
        changes.push(Change {
            path: p.clone(),
            from_host,
            unique,
            size,
        });
    }
    changes.sort_by_key(|x| x.unique);
    Ok(Plan {
        changes,
        same,
        git_sizes,
    })
}
pub fn actions(plan: &Plan, c: &Choice, a: &Snapshot, b: &Snapshot) -> Result<Vec<Change>> {
    ensure!(
        c.discard
            .iter()
            .all(|p| plan.changes.iter().any(|x| x.unique && &x.path == p)),
        "Неверный список удаления"
    );
    let mut list = plan.changes.clone();
    if let Some(h) = c.git_from_host {
        let src = if h { a } else { b };
        ensure!(
            src.git && src.files.contains_key(".git/HEAD"),
            "Не найден .git/HEAD"
        );
        list.extend(
            src.files
                .iter()
                .filter(|(p, _)| p.starts_with(".git/"))
                .map(|(p, m)| Change {
                    path: p.clone(),
                    from_host: h,
                    unique: false,
                    size: m.size,
                }),
        );
    }
    Ok(list)
}

pub fn set_time(f: &File, ticks: u64) -> Result<()> {
    let offset = 116444736000000000u64;
    let d = ticks.abs_diff(offset);
    let delta = Duration::new(d / 10000000, (d % 10000000) as u32 * 100);
    let t = if ticks >= offset {
        UNIX_EPOCH.checked_add(delta)
    } else {
        UNIX_EPOCH.checked_sub(delta)
    };
    f.set_modified(t.context("Ошибочная дата")?)?;
    Ok(())
}

// Check each parent separately: never traverse a junction or use a short-name alias.
fn resolve(root: &Path, rel: &str, create: bool) -> Result<PathBuf> {
    let mut p = root.to_owned();
    safe_meta(root)?;
    for part in rel.split('/') {
        let next = p.join(part);
        if next.try_exists()? {
            safe_meta(&next)?;
            ensure!(
                fs::read_dir(&p)?.any(|e| e.is_ok_and(|e| e.file_name() == part)),
                "Конфликт имён: {rel}"
            );
        } else if create && next != root.join(rel) {
            fs::create_dir(&next)?
        }
        p = next;
    }
    Ok(p)
}
fn recycle(path: &Path) -> Result<()> {
    trash::delete(path)
        .with_context(|| format!("Не удалось переместить в корзину: {}", path.display()))?;
    ensure!(!path.try_exists()?, "Файл остался на месте");
    Ok(())
}
pub struct Stage {
    temp: TempDir,
}

pub struct Mirror {
    pub changes: Vec<Change>,
    pub removed: Vec<String>,
    pub dirs: usize,
    pub bytes: u64,
}

pub fn mirror(src: &Snapshot, dst: &Snapshot, from_host: bool) -> Result<Mirror> {
    // Validate each tree independently. The same path may change type across trees.
    for tree in [src, dst] {
        ensure!(
            !tree.git && tree.git_dirs.is_empty(),
            "Неверный режим передачи"
        );
        let mut names = BTreeSet::new();
        for path in tree.dirs.iter().chain(tree.files.keys()) {
            let name = match path.rsplit_once('/') {
                Some((parent, name)) => {
                    ensure!(tree.dirs.contains(parent), "Нет каталога для {path}");
                    name
                }
                None => path.as_str(),
            };
            component(name)?;
            let lower = name.to_ascii_lowercase();
            ensure!(lower != ".git" && !skip(&lower), "Исключённый путь: {path}");
            ensure!(names.insert(path.to_lowercase()), "Конфликт имён: {path}");
        }
    }
    let mut bytes = 0u64;
    let mut changes = Vec::new();
    for (path, info) in &src.files {
        ensure!(info.hash.len() == 64, "Неверная контрольная сумма");
        bytes = bytes
            .checked_add(info.size)
            .context("Слишком большой объём данных")?;
        changes.push(Change {
            path: path.clone(),
            from_host,
            unique: !dst.files.contains_key(path),
            size: info.size,
        });
    }
    let removed = dst
        .files
        .keys()
        .filter(|p| !src.files.contains_key(*p))
        .cloned()
        .chain(dst.dirs.difference(&src.dirs).map(|p| format!("{p}/")))
        .collect();
    Ok(Mirror {
        changes,
        removed,
        dirs: src.dirs.len(),
        bytes,
    })
}

impl Stage {
    pub fn full(root: &Path, src: &Snapshot) -> Result<Self> {
        let stage = Self::new(root.parent().context("Нет родительской папки")?)?;
        for dir in &src.dirs {
            fs::create_dir(resolve(stage.temp.path(), dir, false)?)?;
        }
        Ok(stage)
    }
    pub fn replace(self, root: &Path, excluded: &[String]) -> Result<()> {
        // Prepare all parents before moving local data. A file in the incoming
        // tree cannot replace a directory that contains a local exclusion.
        let mut moves = Vec::new();
        for rel in excluded {
            let dest = resolve(self.temp.path(), rel, true)
                .with_context(|| format!("Не удалось сохранить исключение {rel}"))?;
            ensure!(
                dest.parent().is_some_and(Path::is_dir),
                "Файл мешает сохранить исключение {rel}"
            );
            ensure!(!dest.try_exists()?, "Конфликт с исключением {rel}");
            moves.push((rel, dest));
        }
        let backup = Builder::new()
            .prefix("PairSync-backup-")
            .tempdir_in(root.parent().context("Нет родительской папки")?)?;
        let old = backup
            .path()
            .join(root.file_name().context("Нет имени папки")?);
        safe_meta(root)?;
        // Disarm automatic deletion before moving any user data into the backup.
        let parent = backup.keep();
        if let Err(e) = fs::rename(root, &old) {
            let _ = fs::remove_dir(parent);
            return Err(e).context("Не удалось переместить папку. Закрой открытые файлы.");
        }
        let mut moved = 0;
        let install = (|| -> Result<()> {
            for (rel, dest) in &moves {
                fs::rename(old.join(rel), dest)
                    .with_context(|| format!("Не удалось сохранить {rel}"))?;
                moved += 1;
            }
            fs::rename(self.temp.path(), root)?;
            Ok(())
        })();
        if let Err(e) = install {
            for (rel, dest) in moves[..moved].iter().rev() {
                if let Err(err) = fs::rename(dest, old.join(rel)) {
                    let stage = self.temp.keep();
                    bail!(
                        "Не удалось вернуть {rel}: {err}. Данные сохранены в {} и {}",
                        old.display(),
                        stage.display()
                    );
                }
            }
            fs::rename(&old, root)
                .with_context(|| format!("Восстанови папку из {}", old.display()))?;
            let _ = fs::remove_dir(parent);
            return Err(e).context("Не удалось заменить папку. Старая версия восстановлена.");
        }
        let _ = self.temp.keep();
        recycle(&old).with_context(|| {
            format!("Папка заменена. Проверь старую версию в {}", old.display())
        })?;
        let _ = fs::remove_dir(parent);
        Ok(())
    }
    pub fn new(root: &Path) -> Result<Self> {
        Ok(Self {
            temp: Builder::new().prefix(TMP).tempdir_in(root)?,
        })
    }
    pub fn create(&self, p: &str) -> Result<File> {
        let path = resolve(self.temp.path(), p, true)?;
        Ok(File::create_new(path)?)
    }
    pub fn git_dirs(&self, remote: &Snapshot) -> Result<()> {
        fs::create_dir(self.temp.path().join(".git"))?;
        for p in &remote.git_dirs {
            fs::create_dir(self.temp.path().join(p))?;
        }
        Ok(())
    }
    pub fn commit(
        self,
        root: &Path,
        own: &Snapshot,
        list: &[Change],
        choice: &Choice,
        host: bool,
    ) -> Result<()> {
        for x in list.iter().filter(|x| {
            x.from_host != host && !x.path.starts_with(".git/") && !choice.discard.contains(&x.path)
        }) {
            let dest = resolve(root, &x.path, true)?;
            if let Some(before) = own.files.get(&x.path) {
                ensure!(
                    &stamp(&dest, &safe_meta(&dest)?)? == before,
                    "Файл изменился: {}",
                    x.path
                );
                recycle(&dest)?;
            }
            let src = self.temp.path().join(&x.path);
            // Never overwrite a file created after the last check.
            tempfile::TempPath::try_from_path(src)?
                .persist_noclobber(&dest)
                .with_context(|| format!("Не удалось сохранить {}", dest.display()))?;
        }
        if choice.git_from_host == Some(!host) {
            let dest = resolve(root, ".git", false)?;
            if own.git {
                recycle(&dest)?
            }
            ensure!(!dest.try_exists()?, "Папка .git уже существует");
            fs::rename(self.temp.path().join(".git"), dest)?;
        }
        for p in &choice.discard {
            if let Some(before) = own.files.get(p) {
                let dest = resolve(root, p, false)?;
                ensure!(
                    &stamp(&dest, &safe_meta(&dest)?)? == before,
                    "Файл изменился: {p}"
                );
                recycle(&dest)?;
            }
        }
        Ok(())
    }
}
pub fn check_unchanged(root: &Path, s: &Snapshot, git: bool) -> Result<()> {
    if &scan(root, git)? != s {
        bail!("После сравнения файлы изменились. Повтори синхронизацию.")
    }
    Ok(())
}
