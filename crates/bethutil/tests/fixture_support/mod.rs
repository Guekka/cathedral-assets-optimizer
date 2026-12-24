use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

use fs2::FileExt;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

fn restore_permissions(name: &str, destination: &Path) {
    #[cfg(unix)]
    if name == "exe" {
        use std::os::unix::fs::PermissionsExt;
        for executable in ["hkx32to64", "hkx64to32.exe", "hkx32to64.exe"] {
            fs::set_permissions(
                destination.join(executable),
                fs::Permissions::from_mode(0o755),
            )
            .expect("make fixture converter executable");
        }
    }
    #[cfg(not(unix))]
    let _ = (name, destination);
}

pub fn root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        std::env::var_os("CAO_TEST_FIXTURE_DIR").map_or_else(
            || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/bethutil-fixtures"),
            PathBuf::from,
        )
    })
}

fn fingerprint(path: &Path) -> String {
    let bytes = fs::read(path).expect("read fixture archive for fingerprinting");
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn prepare_one(name: &str) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(format!("{name}.7z"));
    let destination = root().join(name);
    let lock_dir = root().join(".locks");
    fs::create_dir_all(&lock_dir).expect("create fixture lock directory");
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(lock_dir.join(name))
        .expect("open fixture lock");
    lock.lock_exclusive().expect("lock fixture extraction");

    let digest = fingerprint(&source);
    let marker = destination.join(".cao-extracted");
    if fs::read_to_string(&marker).ok().as_deref() == Some(&digest) {
        restore_permissions(name, &destination);
        FileExt::unlock(&lock).expect("unlock fixture extraction");
        return;
    }

    let temporary = root().join(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&temporary);
    sevenz_rust2::decompress_file(&source, &temporary)
        .unwrap_or_else(|error| panic!("extract fixture {}: {error}", source.display()));
    restore_permissions(name, &temporary);
    fs::write(temporary.join(".cao-extracted"), digest).expect("record fixture fingerprint");
    let _ = fs::remove_dir_all(&destination);
    fs::rename(&temporary, &destination).expect("publish extracted fixture");
    FileExt::unlock(&lock).expect("unlock fixture extraction");
}

pub fn prepare(names: &[&str]) -> &'static Path {
    for name in names {
        prepare_one(name);
    }
    root()
}
