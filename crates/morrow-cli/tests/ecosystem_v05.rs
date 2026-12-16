//! End-to-end tests for the v0.5 ecosystem: hosted-style registry over HTTP,
//! accounts, publishing, signatures, installs, git dependencies and custom
//! toolchains. Every test runs the real `morrow` binary and real artifacts.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let index = COUNTER.fetch_add(1, Ordering::SeqCst);
    let directory =
        std::env::temp_dir().join(format!("morrow-v05-{}-{label}-{index}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

fn morrow(home: &Path, cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_morrow"))
        .args(args)
        .current_dir(cwd)
        .env("MORROW_HOME", home)
        .env("HOME", home)
        .env_remove("MORROW_REGISTRY")
        .env_remove("MORROW_REGISTRY_URL")
        .env_remove("MORROW_TOKEN")
        .env_remove("MORROW_PASSWORD")
        .env_remove("MORROW_PLUGIN_HOME")
        .env_remove("MORROW_TOOLCHAIN_HOME")
        .env_remove("MORROW_REGISTRY_ROOT")
        .env_remove("MORROW_REGISTRY_BIND")
        .env_remove("MORROW_SYSTEM_HOME")
        .output()
        .unwrap_or_else(|error| panic!("morrow {args:?}: {error}"))
}

fn ok(output: &Output) -> String {
    assert!(
        output.status.success(),
        "morrow failed: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn err(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

struct RegistryServer {
    child: Child,
    url: String,
}

impl Drop for RegistryServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start_registry(root: &Path, home: &Path) -> RegistryServer {
    let port = free_port();
    let child = Command::new(env!("CARGO_BIN_EXE_morrow"))
        .args([
            "registry",
            "serve",
            "--root",
            root.to_str().unwrap(),
            "--bind",
        ])
        .arg(format!("127.0.0.1:{port}"))
        .env("MORROW_HOME", home)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("start registry");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) {
            let request =
                "GET /api/v1/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(request.as_bytes());
            let mut response = String::new();
            let _ = stream.read_to_string(&mut response);
            if response.contains("\"status\": \"ok\"") {
                return RegistryServer {
                    child,
                    url: format!("http://127.0.0.1:{port}"),
                };
            }
        }
        if Instant::now() > deadline {
            panic!("registry server did not become healthy");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, text).unwrap();
}

fn library_project(directory: &Path, name: &str, version: &str) {
    write(
        &directory.join("morrow.toml"),
        &format!(
            "[package]\nname = \"{name}\"\nversion = \"{version}\"\nkind = \"library\"\ndescription = \"A math helper library\"\nlicense = \"MIT\"\nauthors = [\"Alice\"]\nkeywords = [\"math\", \"demo\"]\ncategories = [\"tools\"]\n"
        ),
    );
    write(
        &directory.join("src/lib.morrow"),
        "/**\n * Doubles a number.\n * @param {Int} x - Input number.\n * @returns {Int} Twice the input.\n */\npub fn double(x: Int) -> Int = x * 2\n",
    );
}

fn app_project(directory: &Path, name: &str, body: &str) {
    write(
        &directory.join("morrow.toml"),
        &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nkind = \"application\"\n"),
    );
    write(&directory.join("src/main.morrow"), body);
}

#[test]
fn remote_registry_end_to_end_with_accounts_signatures_and_offline_install() {
    let base = temp_dir("remote");
    let home = base.join("home");
    let server = start_registry(&base.join("registry"), &home);
    let url = server.url.as_str();

    // Registering saves a token and sets the default registry.
    let registered = morrow(
        &home,
        &base,
        &[
            "pkg",
            "register",
            "--username",
            "alice",
            "--password",
            "password one",
            "--registry",
            url,
        ],
    );
    ok(&registered);
    let config = std::fs::read_to_string(home.join("config.toml")).unwrap();
    assert!(config.contains("morrow_"), "{config}");
    assert!(config.contains(url), "{config}");

    // Publish 1.0.0 through the saved default registry.
    let library = base.join("mathlib");
    library_project(&library, "mathlib", "1.0.0");
    ok(&morrow(&home, &library, &["pkg", "publish", "."]));
    // Re-publishing an existing version is a conflict and never overwrites it.
    let conflict = morrow(&home, &library, &["pkg", "publish", "."]);
    assert_eq!(conflict.status.code(), Some(1));
    assert!(err(&conflict).contains("immutable"), "{}", err(&conflict));

    let searched = ok(&morrow(&home, &base, &["pkg", "search", "math"]));
    assert!(searched.contains("mathlib 1.0.0"), "{searched}");
    let json = ok(&morrow(&home, &base, &["pkg", "info", "mathlib", "--json"]));
    assert!(json.contains("\"name\": \"mathlib\""), "{json}");
    assert!(json.contains("\"latest_version\": \"1.0.0\""), "{json}");
    assert!(json.contains("\"kind\": \"library\""), "{json}");
    assert!(
        json.contains("docs_markdown") || json.contains("\"authors\""),
        "{json}"
    );
    let info = ok(&morrow(&home, &base, &["pkg", "info", "mathlib"]));
    assert!(info.contains("owner") || info.contains("alice"), "{info}");

    // Download, verify a package without a signature, then with one.
    let downloaded = base.join("downloaded.mpk");
    ok(&morrow(
        &home,
        &base,
        &[
            "pkg",
            "download",
            "mathlib@1.0.0",
            "-o",
            downloaded.to_str().unwrap(),
        ],
    ));
    let unsigned = ok(&morrow(
        &home,
        &base,
        &["pkg", "verify", downloaded.to_str().unwrap()],
    ));
    assert!(unsigned.contains("no signature file"), "{unsigned}");

    let key = base.join("alice.key");
    let keygen = ok(&morrow(
        &home,
        &base,
        &["pkg", "keygen", "-o", key.to_str().unwrap()],
    ));
    assert!(keygen.contains("public key:"), "{keygen}");
    assert!(key.is_file());
    let signature = base.join("custom.sig.json");
    ok(&morrow(
        &home,
        &base,
        &[
            "pkg",
            "sign",
            downloaded.to_str().unwrap(),
            "--key",
            key.to_str().unwrap(),
            "-o",
            signature.to_str().unwrap(),
        ],
    ));
    let verified = ok(&morrow(
        &home,
        &base,
        &[
            "pkg",
            "verify",
            downloaded.to_str().unwrap(),
            "--signature",
            signature.to_str().unwrap(),
        ],
    ));
    assert!(verified.contains("verified `mathlib` 1.0.0"), "{verified}");
    // Tampering with the archive breaks verification.
    let mut bytes = std::fs::read(&downloaded).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0x55;
    let tampered = base.join("tampered.mpk");
    std::fs::write(&tampered, bytes).unwrap();
    let bad = morrow(
        &home,
        &base,
        &[
            "pkg",
            "verify",
            tampered.to_str().unwrap(),
            "--signature",
            signature.to_str().unwrap(),
        ],
    );
    assert_eq!(bad.status.code(), Some(1));
    assert!(!err(&bad).trim().is_empty(), "tampering must be reported");

    // Publish 1.0.1 with a signature; the registry stores and returns it.
    library_project(&library, "mathlib", "1.0.1");
    ok(&morrow(
        &home,
        &library,
        &["pkg", "publish", ".", "--sign", key.to_str().unwrap()],
    ));
    let signed_download = base.join("signed.mpk");
    let download = ok(&morrow(
        &home,
        &base,
        &[
            "pkg",
            "download",
            "mathlib@1.0.1",
            "-o",
            signed_download.to_str().unwrap(),
        ],
    ));
    assert!(download.contains("signed by"), "{download}");
    assert!(base.join("signed.mpk.sig.json").is_file());
    let verified = ok(&morrow(
        &home,
        &base,
        &["pkg", "verify", signed_download.to_str().unwrap()],
    ));
    assert!(verified.contains("verified `mathlib` 1.0.1"), "{verified}");

    // A consuming project adds the dependency, installs it, and shows the tree.
    let app = base.join("app");
    app_project(&app, "app", "fn main() { print(\"app\") }\n");
    ok(&morrow(&home, &app, &["pkg", "add", "mathlib"]));
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    assert!(manifest.contains("^1.0.1"), "{manifest}");
    assert!(manifest.contains(url), "{manifest}");
    let installed = ok(&morrow(&home, &app, &["pkg", "install"]));
    assert!(installed.contains("cached `mathlib` 1.0.1"), "{installed}");
    assert!(app.join(".morrow/packages/mathlib.mpk").is_file());
    let lock = std::fs::read_to_string(app.join("morrow.lock")).unwrap();
    assert!(lock.contains("version = \"1.0.1\""), "{lock}");
    assert!(
        lock.contains(&format!("source = \"registry+{url}\"")),
        "{lock}"
    );
    assert!(lock.contains("sha256 = "), "{lock}");
    let cache = home.join("cache/packages/mathlib-1.0.1.mpk");
    assert!(
        cache.is_file(),
        "shared cache missing at {}",
        cache.display()
    );
    let tree = ok(&morrow(&home, &app, &["pkg", "tree", "--json"]));
    assert!(tree.contains("\"name\": \"mathlib\""), "{tree}");
    assert!(tree.contains("\"version\": \"1.0.1\""), "{tree}");

    // Offline install works from the shared cache with the lockfile.
    let offline_app = base.join("offline-app");
    app_project(
        &offline_app,
        "offline-app",
        "fn main() { print(\"offline\") }\n",
    );
    std::fs::copy(app.join("morrow.toml"), offline_app.join("morrow.toml")).unwrap();
    std::fs::copy(app.join("morrow.lock"), offline_app.join("morrow.lock")).unwrap();
    ok(&morrow(
        &home,
        &offline_app,
        &["pkg", "install", "--offline"],
    ));
    assert!(offline_app.join(".morrow/packages/mathlib.mpk").is_file());

    // A second user cannot yank or change owners until added as an owner.
    let bob_home = base.join("bob-home");
    ok(&morrow(
        &bob_home,
        &base,
        &[
            "pkg",
            "register",
            "--username",
            "bob",
            "--password",
            "password two",
            "--registry",
            url,
        ],
    ));
    let denied = morrow(
        &bob_home,
        &base,
        &["pkg", "yank", "mathlib@1.0.1", "--reason", "not mine"],
    );
    assert_eq!(denied.status.code(), Some(1));
    assert!(err(&denied).contains("owner"), "{}", err(&denied));
    let added = ok(&morrow(
        &home,
        &base,
        &["pkg", "owners", "mathlib", "--add", "bob"],
    ));
    assert!(added.contains("bob"), "{added}");
    ok(&morrow(
        &bob_home,
        &base,
        &["pkg", "yank", "mathlib@1.0.1", "--reason", "bad release"],
    ));
    let after_yank = ok(&morrow(&home, &base, &["pkg", "info", "mathlib", "--json"]));
    assert!(after_yank.contains("\"yanked\": true"), "{after_yank}");
    assert!(after_yank.contains("bad release"), "{after_yank}");

    // Account commands: whoami, logout, login with password, login with token.
    let whoami = ok(&morrow(&home, &base, &["pkg", "whoami", "--json"]));
    assert!(whoami.contains("\"username\": \"alice\""), "{whoami}");
    ok(&morrow(&home, &base, &["pkg", "logout"]));
    let anonymous = morrow(&home, &base, &["pkg", "whoami"]);
    assert_eq!(anonymous.status.code(), Some(1));
    ok(&morrow(
        &home,
        &base,
        &[
            "pkg",
            "login",
            "--username",
            "alice",
            "--password",
            "password one",
            "--registry",
            url,
        ],
    ));
    let token = ok(&morrow(
        &bob_home,
        &base,
        &[
            "pkg",
            "token",
            "create",
            "--username",
            "bob",
            "--password",
            "password two",
            "--registry",
            url,
        ],
    ));
    let token_value = token
        .lines()
        .find_map(|line| line.strip_prefix("token: "))
        .expect("token line")
        .to_string();
    ok(&morrow(
        &bob_home,
        &base,
        &["pkg", "login", "--token", &token_value, "--registry", url],
    ));
    let bob = ok(&morrow(&bob_home, &base, &["pkg", "whoami"]));
    assert!(bob.contains("user: bob"), "{bob}");

    // Toolchain packages publish like any other package; the registry exposes
    // the parsed toolchain.toml and another machine can install by name.
    let tool_project = base.join("toolpick");
    write(
        &tool_project.join("morrow.toml"),
        "[package]\nname = \"toolpick\"\nversion = \"0.1.0\"\nkind = \"toolchain\"\n",
    );
    write(
        &tool_project.join("toolchain.toml"),
        "[toolchain]\nname = \"toolpick\"\nversion = \"0.1.0\"\nkind = \"native\"\nhosts = [\"linux\", \"x86_64-linux-gnu\"]\ntargets = [\"x86_64-linux-gnu\"]\npermissions = [\"execute\"]\n\n[vm]\nkind = \"native\"\ncommand = \"bin/vm.sh\"\n\n[sdk]\nname = \"toolpick-sdk\"\nversion = \"0.1.0\"\n",
    );
    write(&tool_project.join("bin/vm.sh"), "#!/bin/sh\nexit 0\n");
    ok(&morrow(&home, &tool_project, &["pkg", "publish", "."]));
    let detail = ok(&morrow(
        &home,
        &base,
        &["pkg", "info", "toolpick", "--json"],
    ));
    assert!(detail.contains("\"toolchain\""), "{detail}");
    assert!(detail.contains("\"name\": \"toolpick-sdk\""), "{detail}");
    assert!(detail.contains("\"x86_64-linux-gnu\""), "{detail}");
    let tool_home = base.join("tool-home");
    let installed_tool = ok(&morrow(
        &tool_home,
        &base,
        &["toolchain", "install", "toolpick", "--registry", url],
    ));
    assert!(
        installed_tool.contains("installed toolchain `toolpick` 0.1.0"),
        "{installed_tool}"
    );
    let tool_info = ok(&morrow(
        &tool_home,
        &base,
        &["toolchain", "info", "toolpick", "--json"],
    ));
    assert!(tool_info.contains("\"vm\""), "{tool_info}");
    assert!(tool_info.contains("\"toolpick-sdk\""), "{tool_info}");

    let _ = std::fs::remove_dir_all(&base);
}

#[cfg(unix)]
#[test]
fn git_dependencies_are_pinned_in_the_lockfile() {
    let base = temp_dir("git");
    let home = base.join("home");
    let repository = base.join("gitlib-src");
    library_project(&repository, "gitlib", "0.1.0");
    let git = |arguments: &[&str]| {
        let output = Command::new("git")
            .arg("-C")
            .arg(&repository)
            .args(arguments)
            .output()
            .expect("git must be installed for this test");
        assert!(
            output.status.success(),
            "git {arguments:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    };
    git(&["init", "-q"]);
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "commit",
        "-qm",
        "first",
    ]);
    git(&["tag", "v0.1.0"]);
    let commit = git(&["rev-parse", "HEAD"]);

    let app = base.join("app");
    app_project(&app, "app", "fn main() { print(\"git\") }\n");
    let url = format!("file://{}", repository.display());
    ok(&morrow(
        &home,
        &app,
        &["pkg", "add", "gitlib", "--git", &url, "--tag", "v0.1.0"],
    ));
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    assert!(manifest.contains("git = "), "{manifest}");
    assert!(manifest.contains("tag = \"v0.1.0\""), "{manifest}");

    ok(&morrow(&home, &app, &["pkg", "install"]));
    let lock = std::fs::read_to_string(app.join("morrow.lock")).unwrap();
    assert!(lock.contains(&format!("commit = \"{commit}\"")), "{lock}");
    assert!(lock.contains(&format!("source = \"git+{url}\"")), "{lock}");
    assert!(app.join(".morrow/packages/gitlib.mpk").is_file());
    let tree = ok(&morrow(&home, &app, &["pkg", "tree", "--json"]));
    assert!(tree.contains("\"name\": \"gitlib\""), "{tree}");
    assert!(tree.contains("\"version\": \"0.1.0\""), "{tree}");

    // A new commit on the branch does not change a locked install.
    write(
        &repository.join("src/lib.morrow"),
        "pub fn double(x: Int) -> Int = x * 3\n",
    );
    library_project_file_version_only(&repository, "0.2.0");
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "commit",
        "-qm",
        "second",
    ]);
    ok(&morrow(&home, &app, &["pkg", "install"]));
    let lock = std::fs::read_to_string(app.join("morrow.lock")).unwrap();
    assert!(lock.contains(&format!("commit = \"{commit}\"")), "{lock}");
    assert!(lock.contains("version = \"0.1.0\""), "{lock}");

    // Offline install uses the git cache and the locked commit.
    let offline_app = base.join("offline-app");
    app_project(
        &offline_app,
        "offline-app",
        "fn main() { print(\"offline\") }\n",
    );
    std::fs::copy(app.join("morrow.toml"), offline_app.join("morrow.toml")).unwrap();
    std::fs::copy(app.join("morrow.lock"), offline_app.join("morrow.lock")).unwrap();
    ok(&morrow(
        &home,
        &offline_app,
        &["pkg", "install", "--offline"],
    ));
    let lock = std::fs::read_to_string(offline_app.join("morrow.lock")).unwrap();
    assert!(lock.contains("version = \"0.1.0\""), "{lock}");
    assert!(offline_app.join(".morrow/packages/gitlib.mpk").is_file());

    let _ = std::fs::remove_dir_all(&base);
}

fn library_project_file_version_only(directory: &Path, version: &str) {
    let path = directory.join("morrow.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    let updated = text
        .lines()
        .map(|line| {
            if line.starts_with("version = ") {
                format!("version = \"{version}\"")
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(path, format!("{updated}\n")).unwrap();
}

#[cfg(unix)]
#[test]
fn toolchains_select_compile_run_and_enforce_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let base = temp_dir("toolchain");
    let home = base.join("home");
    let binary = env!("CARGO_BIN_EXE_morrow");

    // A native toolchain whose compiler delegates to the built-in native
    // backend and whose VM delegates to `morrow vm`.
    let toolchain = base.join("custom-toolchain");
    write(
        &toolchain.join("morrow.toml"),
        "[package]\nname = \"custom-toolchain\"\nversion = \"0.1.0\"\nkind = \"toolchain\"\n",
    );
    write(
        &toolchain.join("toolchain.toml"),
        "[toolchain]\nname = \"custom\"\nversion = \"0.1.0\"\nkind = \"native\"\ndescription = \"Test toolchain\"\nhosts = []\ntargets = []\npermissions = [\"execute\", \"project-read\"]\n\n[compiler]\nkind = \"native\"\ncommand = \"bin/compiler.sh\"\nargs = [\"--from-toolchain\"]\n\n[vm]\nkind = \"native\"\ncommand = \"bin/vm.sh\"\n",
    );
    write(
        &toolchain.join("bin/compiler.sh"),
        &format!(
            "#!/bin/sh\n# contract: <source> -o <output> --target <target>\nif [ \"$1\" != \"--from-toolchain\" ]; then echo \"missing toolchain args\" >&2; exit 3; fi\nshift\nexec \"{binary}\" build \"$1\" -o \"$3\" --target \"$5\" >/dev/null\n"
        ),
    );
    write(
        &toolchain.join("bin/vm.sh"),
        &format!("#!/bin/sh\nexec \"{binary}\" vm \"$@\"\n"),
    );
    for script in ["bin/compiler.sh", "bin/vm.sh"] {
        let path = toolchain.join(script);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    let installed = ok(&morrow(
        &home,
        &base,
        &["toolchain", "install", toolchain.to_str().unwrap()],
    ));
    assert!(
        installed.contains("installed toolchain `custom` 0.1.0"),
        "{installed}"
    );
    let list = ok(&morrow(&home, &base, &["toolchain", "list"]));
    assert!(list.contains("custom 0.1.0"), "{list}");
    let info = ok(&morrow(
        &home,
        &base,
        &["toolchain", "info", "custom", "--json"],
    ));
    assert!(info.contains("\"components\""), "{info}");
    assert!(info.contains("\"compiler\""), "{info}");
    assert!(info.contains("\"vm\""), "{info}");

    let app = base.join("app");
    app_project(
        &app,
        "app",
        "fn main() {\n    print(\"Hello from toolchain!\")\n}\n",
    );

    // Without a grant the CLI refuses to run any component.
    let refused = morrow(
        &home,
        &app,
        &[
            "build",
            "--toolchain",
            "custom",
            "src/main.morrow",
            "-o",
            "out",
        ],
    );
    assert_eq!(refused.status.code(), Some(1));
    assert!(err(&refused).contains("permission"), "{}", err(&refused));
    assert!(err(&refused).contains("grant"), "{}", err(&refused));
    assert!(!app.join("out").exists());

    // Grant the declared permissions and pin the toolchain in the project.
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    write(
        &app.join("morrow.toml"),
        &format!("{manifest}\n[toolchain]\ngrant = [\"execute\", \"project-read\"]\n"),
    );
    ok(&morrow(&home, &app, &["toolchain", "use", "custom"]));
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    assert!(manifest.contains("use = \"custom@0.1.0\""), "{manifest}");
    assert!(
        manifest.contains("grant = [\"execute\", \"project-read\"]"),
        "{manifest}"
    );

    // The project pin selects the custom compiler for native builds.
    let built = ok(&morrow(
        &home,
        &app,
        &["build", "src/main.morrow", "-o", "out"],
    ));
    assert!(built.contains("with toolchain `custom` 0.1.0"), "{built}");
    let run = Command::new(app.join("out")).output().unwrap();
    assert!(run.status.success());
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "Hello from toolchain!\n"
    );

    // `morrow run` uses the custom VM with the generated image.
    let ran = ok(&morrow(&home, &app, &["run", "src/main.morrow"]));
    assert_eq!(ran, "Hello from toolchain!\n");

    // A Morrow-implemented VM component runs through the interpreter.
    let morrow_toolchain = base.join("morrow-vm-toolchain");
    write(
        &morrow_toolchain.join("toolchain.toml"),
        "[toolchain]\nname = \"morrow-vm\"\nversion = \"0.1.0\"\nkind = \"morrow\"\npermissions = [\"execute\"]\n\n[vm]\nkind = \"morrow\"\ncommand = \"vm.morrow\"\n",
    );
    write(
        &morrow_toolchain.join("vm.morrow"),
        "fn main(args: Args) {\n    print(\"morrow vm got {args.len()} argument(s)\")\n}\n",
    );
    let installed = ok(&morrow(
        &home,
        &app,
        &[
            "toolchain",
            "install",
            "--project",
            morrow_toolchain.to_str().unwrap(),
        ],
    ));
    assert!(installed.contains("(project)"), "{installed}");
    ok(&morrow(&home, &app, &["toolchain", "use", "morrow-vm"]));
    let ran = ok(&morrow(&home, &app, &["run", "src/main.morrow"]));
    assert_eq!(ran, "morrow vm got 1 argument(s)\n");
    ok(&morrow(&home, &app, &["toolchain", "use", "--clear"]));
    let interpreter = ok(&morrow(&home, &app, &["run", "src/main.morrow"]));
    assert_eq!(interpreter, "Hello from toolchain!\n");
    ok(&morrow(
        &home,
        &app,
        &["toolchain", "remove", "morrow-vm", "--project"],
    ));
    assert!(!app.join(".morrow/toolchains/morrow-vm").exists());

    // Package the native toolchain and install it from the .mpk on another machine.
    let packaged = ok(&morrow(
        &home,
        &toolchain,
        &[
            "package",
            ".",
            "--out",
            base.join("custom.mpk").to_str().unwrap(),
        ],
    ));
    let _ = packaged;
    let home2 = base.join("home2");
    let installed = ok(&morrow(
        &home2,
        &base,
        &[
            "toolchain",
            "install",
            base.join("custom.mpk").to_str().unwrap(),
        ],
    ));
    assert!(
        installed.contains("installed toolchain `custom` 0.1.0"),
        "{installed}"
    );
    let info = ok(&morrow(&home2, &base, &["toolchain", "info", "custom"]));
    assert!(
        info.contains("compiler: [native] bin/compiler.sh"),
        "{info}"
    );
    // A target that the toolchain does not list is rejected before execution.
    let limited = base.join("limited-toolchain");
    write(
        &limited.join("morrow.toml"),
        "[package]\nname = \"limited-toolchain\"\nversion = \"0.1.0\"\nkind = \"toolchain\"\n",
    );
    write(
        &limited.join("toolchain.toml"),
        "[toolchain]\nname = \"limited\"\nversion = \"0.1.0\"\nkind = \"native\"\ntargets = [\"riscv64-linux-gnu\"]\npermissions = [\"execute\", \"project-read\"]\n\n[compiler]\nkind = \"native\"\ncommand = \"bin/compiler.sh\"\n",
    );
    write(
        &limited.join("bin/compiler.sh"),
        "#!/bin/sh\ntouch should-not-run\nexit 0\n",
    );
    std::fs::set_permissions(
        limited.join("bin/compiler.sh"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    ok(&morrow(
        &home,
        &base,
        &["toolchain", "install", limited.to_str().unwrap()],
    ));
    let bad_target = morrow(
        &home,
        &app,
        &[
            "build",
            "--toolchain",
            "limited",
            "src/main.morrow",
            "-o",
            "rejected",
        ],
    );
    assert_eq!(bad_target.status.code(), Some(1));
    let bad_target_error = err(&bad_target);
    assert!(
        bad_target_error.contains("does not list target"),
        "{bad_target_error}"
    );
    assert!(!app.join("rejected").exists());
    assert!(!app.join("should-not-run").exists());

    let _ = std::fs::remove_dir_all(&base);
}
