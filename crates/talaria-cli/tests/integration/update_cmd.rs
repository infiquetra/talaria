//! Exercise the installed executable only in a disposable home. Release requests stay on loopback.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime};

use serde_json::Value;
use tempfile::TempDir;

use crate::support;

const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, PartialEq)]
struct Entry {
    mode: u32,
    inode: u64,
    modified: SystemTime,
    bytes: Vec<u8>,
}

fn snapshot(home: &Path, read_only: bool) -> BTreeMap<PathBuf, Entry> {
    let mut entries = BTreeMap::new();
    let mut paths = vec![home.to_owned()];
    while let Some(path) = paths.pop() {
        let meta = path.symlink_metadata().unwrap();
        let bytes = if meta.is_symlink() {
            fs::read_link(&path)
                .unwrap()
                .into_os_string()
                .into_encoded_bytes()
        } else if meta.is_dir() {
            paths.extend(fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
            Vec::new()
        } else {
            fs::read(&path).unwrap()
        };
        entries.insert(
            path,
            Entry {
                mode: meta.mode(),
                inode: meta.ino(),
                modified: if read_only || !meta.is_dir() {
                    meta.modified().unwrap()
                } else {
                    SystemTime::UNIX_EPOCH
                },
                bytes,
            },
        );
    }
    entries
}

fn cli(args: &[&str], exit: i32) -> String {
    let home = tempfile::tempdir().unwrap();
    let before = snapshot(home.path(), true);
    let mut command = support::talaria(args, home.path());
    command
        .env("TALARIA_FLIGHT_DIR", home.path().join("flights"))
        .env("SSL_CERT_FILE", home.path().join("no-certificates"));
    let output = support::captured(command, Duration::from_secs(10));
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(exit), "{text}");
    assert_eq!(snapshot(home.path(), true), before, "{text}");
    text
}

#[test]
fn real_check_dispatch_with_no_roots_fails_without_writing_or_recording() {
    let text = cli(&["update", "--check", "--json"], 1);
    assert!(text.contains("trusted certificates"), "{text}");
}

#[test]
fn non_tty_without_yes_refuses_mutation_with_exit_2() {
    let text = cli(&["update"], 2);
    for hint in ["Next step:", "--yes", "--check"] {
        assert!(text.contains(hint), "{text}");
    }
}

#[test]
fn update_version_takes_a_tag_and_global_version_still_prints_the_build() {
    let version = format!("talaria {CURRENT}");
    assert_eq!(
        cli(&["--version"], 0).lines().next(),
        Some(version.as_str())
    );
    let text = cli(&["update", "--version", "v1.2.3"], 2);
    assert!(
        !text.starts_with(&version) && text.contains("--yes"),
        "{text}"
    );
}

#[test]
fn update_has_its_own_help_and_appears_in_long_help() {
    let help = cli(&["update", "--help"], 0);
    for option in [
        "--check",
        "--version",
        "--yes",
        "--require-attestation",
        "--json",
    ] {
        assert!(help.contains(option), "{help}");
    }
    assert!(cli(&["--help"], 0).contains("update"));
}

#[test]
fn update_dependency_versions_stay_with_the_existing_network_stack() {
    let lock: toml::Table = toml::from_str(include_str!("../../../../Cargo.lock")).unwrap();
    let versions = |name: &str| {
        lock["package"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["name"].as_str() == Some(name))
            .map(|p| p["version"].as_str().unwrap())
            .collect::<Vec<_>>()
    };
    for (name, version) in [
        ("rustls", "0.23.46"),
        ("rustls-native-certs", "0.8.5"),
        ("tokio-rustls", "0.26.6"),
        ("hyper", "1.12.0"),
        ("hyper-util", "0.1.21"),
        ("http", "1.5.0"),
        ("http-body-util", "0.1.5"),
        ("flate2", "1.1.10"),
        ("hex", "0.4.3"),
        ("ring", "0.17.14"),
    ] {
        assert_eq!(versions(name), [version], "{name}");
    }
    assert_eq!(versions("sha2"), ["0.10.9", "0.11.0"]);
    for name in [
        "aws-lc-rs",
        "aws-lc-sys",
        "openssl",
        "openssl-sys",
        "native-tls",
        "reqwest",
        "ureq",
        "curl",
        "curl-sys",
        "isahc",
        "self_update",
        "attohttpc",
    ] {
        assert!(versions(name).is_empty(), "{name}");
    }
}

// Use the same standard-library archive writer as tools/package/package.py. A test-only
// certificate covers both loopback names so the host tests cannot pass on a name mismatch.
const SERVER: &str = r#"
import gzip, hashlib, http.client, http.server, io, socket, ssl, subprocess, sys, tarfile
from pathlib import Path

case, latest, name, *targets = sys.argv[1:]
Path('cert.cnf').write_text('''[req]
distinguished_name=dn
prompt=no
x509_extensions=server
[dn]
CN=localhost
[server]
subjectAltName=DNS:localhost,IP:127.0.0.1
basicConstraints=critical,CA:FALSE
''')
subprocess.run(['openssl','req','-x509','-newkey','rsa:2048','-nodes','-days','1',
                '-config','cert.cnf','-keyout','key.pem','-out','cert.pem'],
               check=True, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
tls.load_cert_chain('cert.pem','key.pem')
Path('root.der').write_bytes(ssl.PEM_cert_to_DER_cert(Path('cert.pem').read_text()))

out = io.BytesIO()
with tarfile.open(fileobj=out, mode='w:gz', format=tarfile.USTAR_FORMAT) as tar:
    files = [('talaria', Path('payload').read_bytes()), ('LICENSE', b'license'),
             ('README.md', b'readme')]
    if case == 'extra':
        files.append(('unexpected', b'extra'))
    if case == 'missing':
        files.pop()
    if case == 'duplicate':
        files[-1] = files[1]
    for member, body in files:
        path = '../README.md' if case == 'escape' and member == 'README.md' else member
        info = tarfile.TarInfo(name[:-7] + '/' + path)
        info.mode = 0o755 if member == 'talaria' else 0o644
        if case == 'link' and member == 'README.md':
            info.type, info.linkname, body = tarfile.SYMTYPE, 'LICENSE', b''
        if case == 'hardlink' and member == 'README.md':
            info.type, info.linkname, body = tarfile.LNKTYPE, 'LICENSE', b''
        info.size = len(body)
        tar.addfile(info, io.BytesIO(body))
archive = out.getvalue()
if case == 'bad-header':
    archive = gzip.compress(gzip.decompress(archive).replace(b'ustar', b'other', 1))
if case == 'truncated':
    archive = archive[:-5]
if case == 'trailing':
    archive += gzip.compress(b'another archive')
if case == 'bad-padding':
    archive = gzip.compress(gzip.decompress(archive)[:-1] + b'x')
digest = hashlib.sha256(archive).hexdigest()
rows = []
for target in targets:
    file = f'talaria-1.2.3-{target}.tar.gz'
    if file == name and case == 'no-row':
        continue
    checksum = digest if file == name else hashlib.sha256(file.encode()).hexdigest()
    if file == name and case == 'wrong-hash':
        checksum = '0'*64
    rows.append(f'{checksum}  {file}\n')
    if case == 'duplicate-row' and file == name:
        rows.append(rows[-1])
sums = ''.join(sorted(rows, key=lambda row: row[66:]))
if case == 'tamper':
    archive = b'not gzip'

def log(event):
    with open('events', 'a') as f:
        print(event, file=f)

prefix = '/infiquetra/talaria/releases/'
class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass
    def do_GET(self):
        log(self.path)
        if any(key in self.headers for key in ['Authorization','Proxy-Authorization','Cookie']) or 'fixture-token' in str(self.headers):
            log('credential sent')
        if self.path == prefix + 'latest':
            if case == 'wrong-repo':
                return self.redirect(base + '/other/talaria/releases/tag/v1.2.3')
            if case == 'bad-tag':
                return self.redirect(base + prefix + 'tag/v1.2.3%2Fother')
            return self.redirect(base + prefix + 'tag/v' + latest)
        if self.path == prefix + 'tag/v' + latest:
            return self.reply(b'')
        if self.path == prefix + 'download/v1.2.3/SHA256SUMS':
            return self.redirect(asset + '/sums')
        if self.path == '/sums':
            if case == 'loop':
                return self.redirect(asset + '/sums')
            if case == 'oversize-stream':
                self.send_response(200)
                self.end_headers()
                self.wfile.write(b'x' * (1024 * 1024 + 1))
                return
            if case == 'oversize':
                self.send_response(200)
                self.send_header('Content-Length', str(2**34))
                self.end_headers()
                return
            return self.reply(sums.encode())
        if self.path == prefix + 'download/v1.2.3/' + name:
            return self.reply(archive)
        self.send_error(404)
    do_HEAD = do_GET
    def redirect(self, url):
        self.send_response(302)
        self.send_header('Location', url)
        self.send_header('Set-Cookie', 'session=fixture-token; Path=/')
        self.end_headers()
    def reply(self, data):
        self.send_response(200)
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        if self.command == 'GET':
            self.wfile.write(data)

class Server(http.server.HTTPServer):
    def get_request(self):
        sock, addr = super().get_request()
        if sock.recv(1, socket.MSG_PEEK) in (b'G', b'H'):
            # Some hosts probe every new listener at /. The updater never requests
            # that route. Still catch its user agent or credentials on any path.
            with sock.makefile('rb') as reader:
                request = reader.readline(4096)
                headers = http.client.parse_headers(reader)
            if (not request.startswith((b'GET / HTTP/', b'HEAD / HTTP/'))
                or headers.get('User-Agent', '').startswith('talaria/')
                or any(k in headers for k in ['Authorization', 'Proxy-Authorization', 'Cookie'])
                or 'fixture-token' in str(headers)):
                log('cleartext sent')
            sock.close()
            raise OSError()
        return tls.wrap_socket(sock, server_side=True), addr

server = Server(('127.0.0.1', 0), Handler)
base = 'https://127.0.0.1:' + str(server.server_port)
asset = base.replace('127.0.0.1', 'localhost')
if case == 'downgrade':
    asset = base.replace('https:', 'http:')
print(base, flush=True)
server.serve_forever()
"#;

const TARGETS: [(&str, &str, &str); 4] = [
    ("macos", "aarch64", "aarch64-apple-darwin"),
    ("macos", "x86_64", "x86_64-apple-darwin"),
    ("linux", "x86_64", "x86_64-unknown-linux-musl"),
    ("linux", "aarch64", "aarch64-unknown-linux-musl"),
];
const STANDALONE: &str = "bin/talaria";
const CELLAR: &str = "Cellar/talaria/0.9.7/bin/talaria";
const PIN: &[&str] = &["--yes", "--version", "v1.2.3"];

fn executable(path: &Path, script: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("#!/bin/sh\nset -eu\n{script}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o751)).unwrap();
}

struct Release {
    root: TempDir,
    server: Child,
    base: String,
    home: PathBuf,
    install: PathBuf,
    archive: String,
    case: &'static str,
}

impl Drop for Release {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

impl Release {
    fn new(case: &'static str) -> Self {
        Self::start(case, "1.2.3", STANDALONE)
    }

    fn start(case: &'static str, latest: &str, path: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let home = dir.join("home");
        let install = home.join(path);
        fs::create_dir_all(home.join("tmp")).unwrap();
        fs::create_dir_all(home.join(".hermes")).unwrap();
        fs::write(home.join(".hermes/config.yaml"), b"keep: true\n").unwrap();
        fs::write(dir.join("events"), "").unwrap();
        executable(
            &install,
            &format!(
                r#"echo "installed $*" >> "$HOME/../events"
echo "talaria {CURRENT}""#
            ),
        );
        let smoke = match case {
            "smoke-fail" => "exit 1",
            "smoke-wrong" => "echo 'talaria 1.2.2'",
            "smoke-swap" => {
                r#"mv "$0" "$0.old"
echo changed > "$0"
echo 'talaria 1.2.3'"#
            }
            "smoke-extra" => "echo 'talaria 1.2.3'; echo unrelated",
            _ => "echo 'talaria 1.2.3'",
        };
        executable(
            &dir.join("payload"),
            &format!(
                r#"echo "smoke $*" >> "$HOME/../events"
[ "$*" = "--version" ]
{smoke}"#
            ),
        );
        executable(&dir.join("brew"), r#"echo "brew $*" >> "$HOME/../events""#);
        if case != "absent" {
            let exit = if case == "rejected" { 1 } else { 0 };
            let auth = match case {
                "signed-out" => 1,
                "auth-error" => 2,
                _ => 0,
            };
            executable(
                &dir.join("gh"),
                &format!(
                    r#"echo "gh $*" >> "$HOME/../events"
if [ "$1" = auth ]; then
    if [ "{case}" = signed-out ] && [ -n "${{GH_HOST+x}}" ]; then exit 0; fi
    exit {auth}
fi
if [ "$*" = "--version" ]; then
    if [ "{case}" = broken-config ]; then exit 1; fi
    exit 0
fi
if [ "$*" = "attestation --help" ]; then
    # GitHub CLI 2.4 to 2.45 answer every call of a command they lack this way.
    case "{case}" in
        old-gh) echo 'unknown command "attestation" for "gh"' >&2; exit 1 ;;
        probe-error) exit 2 ;;
        broken-config) echo 'failed to read configuration' >&2; exit 1 ;;
        probe-killed) kill -9 $$ ;;
        probe-hung) echo "hung probe" >> "$HOME/../events"; exec sleep 12 ;;
        *) exit 0 ;;
    esac
fi
if [ "{case}" = verify-hung ]; then echo "hung verify" >> "$HOME/../events"; exec sleep 12; fi
[ "${{GH_HOST-}}" = github.com ]
ls -ld "$(dirname "$3")" | cut -c1-10 >> "$HOME/../events"
exit {exit}"#
                ),
            );
        }

        let (_, _, target) = TARGETS
            .iter()
            .find(|(os, arch, _)| (*os, *arch) == (std::env::consts::OS, std::env::consts::ARCH))
            .unwrap();
        let archive = format!("talaria-1.2.3-{target}.tar.gz");
        let mut server = Command::new("python3")
            .args(["-I", "-c", SERVER, case, latest, &archive])
            .args(TARGETS.map(|(_, _, target)| target))
            .current_dir(dir)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", dir)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut base = String::new();
        BufReader::new(server.stdout.take().unwrap())
            .read_line(&mut base)
            .unwrap();
        if base.is_empty() {
            panic!("release server failed to start: {}", server.wait().unwrap());
        }
        Self {
            root,
            server,
            base: base.trim().to_owned(),
            home,
            install,
            archive,
            case,
        }
    }

    fn link(&mut self) {
        let path = self.home.join("linked/bin/talaria");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        symlink(&self.install, &path).unwrap();
        self.install = path;
    }

    fn events(&self) -> String {
        fs::read_to_string(self.root.path().join("events")).unwrap()
    }

    fn run(&self, args: &[&str], exit: i32) -> String {
        let read_only = args.contains(&"--check") || exit == 2;
        let mut before = snapshot(&self.home, read_only);
        let mut child = Command::new(std::env::current_exe().unwrap());
        child
            .args([
                "--exact",
                "update_cmd::injected_update",
                "--ignored",
                "--nocapture",
                "--quiet",
            ])
            .current_dir(&self.home)
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", "/usr/bin:/bin")
            .env("TMPDIR", self.home.join("tmp"))
            .env("HERMES_HOME", self.home.join(".hermes"))
            .env("TALARIA_FLIGHT_DIR", self.home.join("flights"))
            .env("GH_HOST", "other.invalid")
            .env("GH_TOKEN", "fixture-token")
            .env("GITHUB_TOKEN", "fixture-token")
            .env("SSL_CERT_FILE", self.home.join("empty-ca"))
            .env("SSL_CERT_DIR", self.home.join("tmp"))
            .env("TALARIA_UPDATE_ORIGIN", "https://127.0.0.1:1")
            .env("TEST_RELEASE", &self.base)
            .env("TEST_INSTALL", &self.install)
            .env("TEST_CASE", self.case)
            .env("TEST_ARGS", serde_json::to_string(args).unwrap())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(profile) = support::coverage_profile() {
            child.env("LLVM_PROFILE_FILE", profile);
        }
        // A successful replacement syncs the file before rename. Give a busy
        // filesystem time to flush it without changing the client's deadlines.
        let seconds = if !read_only && exit == 0 { 60 } else { 15 };
        let output = support::captured(child, Duration::from_secs(seconds));
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stdout = stdout.strip_prefix("\nrunning 1 test\n").unwrap_or(&stdout);
        let text = format!("{stdout}{}", String::from_utf8_lossy(&output.stderr));
        let events = self.events();
        assert_eq!(
            output.status.code(),
            Some(exit),
            "{}: {text}\n{events}",
            self.case
        );
        assert!(
            !events.contains("credential sent") && !events.contains("cleartext sent"),
            "{events}"
        );
        assert!(!self.home.join("flights").exists());
        let mut after = snapshot(&self.home, read_only);
        // Only a successful standalone update may change the executable.
        if !read_only && exit == 0 && self.install == self.home.join(STANDALONE) {
            before.remove(&self.install);
            after.remove(&self.install);
        }
        assert_eq!(before, after, "{text}");
        if exit != 0 {
            assert!(text.contains("Next step:"), "{text}");
        }
        if args.contains(&"--json") {
            stdout.to_owned()
        } else {
            text
        }
    }
}

// A separate process isolates HOME, temporary files and synthetic credentials. Only
// the test process reads these settings. The shipped binary cannot override its origin.
#[test]
#[ignore = "run by Release::run in an isolated child process"]
fn injected_update() {
    use talaria_cli::update_cmd::{Origin, run_with_origin};

    let case = std::env::var("TEST_CASE").unwrap();
    let root = std::env::current_dir()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned();
    let mut hosts = vec!["127.0.0.1".to_owned()];
    if case != "off-list" {
        hosts.push("localhost".to_owned());
    }
    let mut roots = Vec::new();
    if case == "wrong-root" {
        let unrelated = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        roots.push(unrelated.cert.der().to_vec());
    } else if case != "untrusted" {
        roots.push(fs::read(root.join("root.der")).unwrap());
    }
    let origin = Origin {
        base: std::env::var("TEST_RELEASE").unwrap().parse().unwrap(),
        allowed_hosts: hosts,
        extra_roots: roots,
        install: PathBuf::from(std::env::var_os("TEST_INSTALL").unwrap()),
        brew: root.join("brew"),
        gh: root.join("gh"),
    };
    let args: Vec<String> = serde_json::from_str(&std::env::var("TEST_ARGS").unwrap()).unwrap();
    std::process::exit(i32::from(run_with_origin(&args, &origin)));
}

#[test]
fn names_match_all_four_packaged_targets() {
    use talaria_cli::update_cmd::archive_name;
    for (os, arch, triple) in TARGETS {
        assert_eq!(
            archive_name("v1.2.3", os, arch).unwrap(),
            format!("talaria-1.2.3-{triple}.tar.gz")
        );
    }
    assert!(archive_name("v1.2.3", "linux", "riscv64").is_none());
}

#[test]
fn default_release_origin_is_limited_to_the_verified_release_hosts() {
    let origin = talaria_cli::update_cmd::Origin::github(PathBuf::from("talaria")).unwrap();
    assert_eq!(origin.base.as_str(), "https://github.com/");
    assert_eq!(
        origin.allowed_hosts,
        ["github.com", "release-assets.githubusercontent.com"]
    );
    assert!(origin.extra_roots.is_empty());
    let source = include_str!("../../src/update_https.rs");
    for name in ["GH_TOKEN", "GITHUB_TOKEN", "TALARIA_UPDATE_ORIGIN"] {
        assert!(!source.contains(name));
    }
}

#[test]
fn invalid_tags_and_unrelated_release_locations_cannot_select_a_download() {
    let f = Release::new("ok");
    for tag in ["1.2.3", "v1.2.3/other", "v1.2.3?x", "v1.2.3%00"] {
        f.run(&["--yes", "--version", tag], 2);
    }
    assert!(f.events().is_empty());
    for case in ["wrong-repo", "bad-tag"] {
        let f = Release::new(case);
        f.run(&["--check"], 1);
        assert_eq!(f.events().lines().count(), 1);
    }
}

#[test]
fn automatic_selection_never_downgrades_and_compares_numbers() {
    let f = Release::start("ok", "0.0.1", STANDALONE);
    let old = snapshot(&f.home, true);
    let json: Value = serde_json::from_str(&f.run(&["--yes", "--json"], 0)).unwrap();
    assert_eq!(json["update_available"], false);
    assert_eq!(old, snapshot(&f.home, true));
    assert!(!f.events().contains("download"));
    let f = Release::start("ok", "0.1000.0", STANDALONE);
    let json: Value = serde_json::from_str(&f.run(&["--check", "--json"], 0)).unwrap();
    assert_eq!(json["update_available"], true);
}

#[test]
fn authentication_tool_error_cannot_silently_skip_verification() {
    let f = Release::new("auth-error");
    f.run(PIN, 1);
    assert!(!f.events().contains("smoke"));
}

#[test]
fn signed_out_status_clears_gh_host_and_continues_without_attestation() {
    let f = Release::new("signed-out");
    let text = f.run(&["--yes"], 0);
    assert!(text.contains("provenance was not checked"), "{text}");
    let events = f.events();
    assert!(events.contains("gh auth status --hostname github.com"));
    assert!(!events.contains("gh attestation"));
    assert!(events.contains("smoke --version"));
}

fn hung_gh_fails_closed(subcommand: &str) {
    let f = Release::new("ok");
    executable(
        &f.root.path().join("gh"),
        &format!(
            r#"if [ "$1" = "{subcommand}" ]; then
    echo "hung $1" >> "$HOME/../events"
    exec sleep 12
fi"#
        ),
    );
    let text = f.run(PIN, 1);
    assert!(text.contains("provenance"), "{text}");
    let events = f.events();
    assert!(events.contains(&format!("hung {subcommand}")));
    assert!(!events.contains("smoke"));
}

#[test]
fn hung_auth_status_stops_the_update() {
    hung_gh_fails_closed("auth");
}

#[test]
fn hung_attestation_verification_stops_the_update() {
    hung_gh_fails_closed("attestation");
}

#[test]
fn signed_in_pre_250_gh_without_attestation_command_continues_with_upgrade_notice_unless_required()
{
    let f = Release::new("old-gh");
    let text = f.run(&["--yes", "--require-attestation"], 1);
    assert!(text.contains("Upgrade the GitHub CLI to 2.50.0"), "{text}");
    assert!(!f.events().contains("smoke"));

    let text = f.run(&["--yes"], 0);
    assert!(text.contains("provenance was not checked"), "{text}");
    assert!(text.contains("2.50.0 or newer"), "{text}");
    let events = f.events();
    assert!(events.contains("gh attestation --help"), "{events}");
    assert!(!events.contains("gh attestation verify"), "{events}");
    assert!(events.contains("smoke --version"), "{events}");

    let f = Release::new("old-gh");
    let json: Value = serde_json::from_str(&f.run(&["--yes", "--json"], 0)).unwrap();
    assert_eq!(json["format"], "talaria.update.v1");
    assert_eq!(json["installed_version"], "1.2.3");
    assert_eq!(json["attestation"], "unavailable");
}

#[test]
fn supported_gh_rejected_attestation_still_stops_even_without_require_attestation() {
    let f = Release::new("rejected");
    let text = f.run(&["--yes"], 1);
    assert!(text.contains("Could not verify build provenance"), "{text}");
    assert!(!text.contains("was not checked"), "{text}");
    let events = f.events();
    let probe = events.find("gh attestation --help").unwrap();
    assert!(probe < events.find("gh attestation verify").unwrap());
    assert!(!events.contains("smoke"), "{events}");
}

#[test]
fn a_hung_verification_stops_the_update_after_the_command_was_found() {
    let f = Release::new("verify-hung");
    let text = f.run(&["--yes"], 1);
    assert!(!text.contains("was not checked"), "{text}");
    let events = f.events();
    assert!(events.contains("hung verify"), "{events}");
    assert!(!events.contains("smoke"), "{events}");
}

/// Only exit 1 from a gh that otherwise works means the command is missing. A gh that supports it
/// exits 1 too when it cannot read its configuration.
#[test]
fn a_probe_that_hangs_crashes_or_fails_oddly_stops_the_update() {
    for case in ["probe-hung", "probe-killed", "probe-error", "broken-config"] {
        let f = Release::new(case);
        let text = f.run(&["--yes"], 1);
        assert!(!text.contains("was not checked"), "{case}: {text}");
        let events = f.events();
        assert!(events.contains("gh attestation --help"), "{case}: {events}");
        assert!(
            !events.contains("gh attestation verify"),
            "{case}: {events}"
        );
        assert!(!events.contains("smoke"), "{case}: {events}");
    }
}

#[test]
fn signed_out_attestation_obeys_the_requirement_and_reports_skips() {
    let f = Release::new("signed-out");
    f.run(&["--yes", "--require-attestation"], 1);
    assert!(!f.events().contains("smoke"));
    let text = f.run(PIN, 0);
    assert!(text.contains("provenance"));
    assert!(!f.events().contains("gh attestation"));
}

#[test]
fn standalone_json_reports_the_verified_install() {
    let f = Release::new("ok");
    let json: Value =
        serde_json::from_str(&f.run(&["--yes", "--json", "--require-attestation"], 0)).unwrap();
    assert_eq!(json["format"], "talaria.update.v1");
    assert_eq!(json["installed_version"], "1.2.3");
    assert_eq!(json["install_kind"], "standalone");
    assert_eq!(json["attestation"], "verified");
}

#[test]
fn detects_homebrew_standalone_and_cargo_target_install_kinds() {
    for (path, linked, kind) in [
        (CELLAR, false, "homebrew"),
        (CELLAR, true, "homebrew"),
        ("project/target/release/talaria", false, "source-build"),
        (".cargo/bin/talaria", false, "source-build"),
        (STANDALONE, false, "standalone"),
    ] {
        let mut f = Release::start("ok", CURRENT, path);
        if linked {
            f.link();
        }
        let json: Value = serde_json::from_str(&f.run(&["--check", "--json"], 0)).unwrap();
        assert_eq!(json["install_kind"], kind, "{path} linked={linked}");
        assert!(!f.events().contains("brew "));
        if kind == "source-build" {
            let text = f.run(&["--yes"], 1);
            assert!(
                text.contains("git pull")
                    && text.contains("cargo build --release")
                    && text.contains("archive"),
                "{text}"
            );
        }
    }
}

#[test]
fn check_reports_up_to_date_and_update_available_in_text_and_json() {
    for (latest, available) in [(CURRENT, false), ("1.2.3", true)] {
        let f = Release::start("ok", latest, STANDALONE);
        let text = f.run(&["--check"], 0);
        for expected in [
            CURRENT,
            latest,
            "standalone",
            if available { "available" } else { "up to date" },
        ] {
            assert!(text.to_lowercase().contains(expected), "{text}");
        }
        let result: Value = serde_json::from_str(&f.run(&["--check", "--json"], 0)).unwrap();
        assert_eq!(result["format"], "talaria.update.v1");
        assert_eq!(result["current_version"], CURRENT);
        assert_eq!(result["latest_version"], latest);
        assert_eq!(result["update_available"], available);
        assert_eq!(result["install_kind"], "standalone");
        let events = f.events();
        assert_eq!(events.matches("/releases/latest").count(), 2, "{events}");
        assert!(
            !events.contains("download") && !events.contains("gh ") && !events.contains("brew ")
        );
    }
}

#[test]
fn standalone_update_verifies_sha256_smoke_checks_binary_and_replaces_atomically() {
    let f = Release::new("ok");
    let mut running = File::open(&f.install).unwrap();
    let original = fs::read(&f.install).unwrap();
    #[cfg(target_os = "linux")]
    let check_rename = watch_install_directory(&f.install);
    f.run(&["--yes"], 0);
    #[cfg(target_os = "linux")]
    check_rename();
    let events = f.events();
    assert!(
        events.contains(&format!("/download/v1.2.3/{}", f.archive)),
        "{events}"
    );
    let verify = events.find("gh attestation verify ").unwrap();
    assert!(
        events[verify..].contains(&format!("{} --repo infiquetra/talaria", f.archive)),
        "{events}"
    );
    assert!(events.contains("drwx------"), "{events}");
    assert!(verify < events.find("smoke --version").unwrap(), "{events}");
    let metadata = f.install.metadata().unwrap();
    assert_eq!(metadata.mode() & 0o7777, 0o755);
    assert_ne!(metadata.ino(), running.metadata().unwrap().ino());
    assert_eq!(
        fs::read(&f.install).unwrap(),
        fs::read(f.root.path().join("payload")).unwrap()
    );
    let mut held = Vec::new();
    running.read_to_end(&mut held).unwrap();
    assert_eq!(held, original);
}

// An old open handle alone would also survive unlink followed by a copy. On
// Linux, require both ends of one rename in the watched installation folder.
#[cfg(target_os = "linux")]
fn watch_install_directory(install: &Path) -> impl FnOnce() {
    use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};

    let fd = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).unwrap();
    inotify::add_watch(
        &fd,
        install.parent().unwrap(),
        WatchFlags::MOVE | WatchFlags::DELETE | WatchFlags::CREATE,
    )
    .unwrap();
    move || {
        let mut buf = [std::mem::MaybeUninit::uninit(); 4096];
        let mut events = inotify::Reader::new(fd, &mut buf);
        let mut source = None;
        let mut replaced = false;
        loop {
            let event = match events.next() {
                Ok(event) => event,
                Err(rustix::io::Errno::AGAIN) => break,
                Err(error) => panic!("reading install events: {error}"),
            };
            if event.file_name() == Some(c"talaria") {
                assert_eq!(event.events(), ReadFlags::MOVED_TO);
                assert_eq!(source, Some(event.cookie()));
                assert!(!replaced);
                replaced = true;
            } else if event.events().contains(ReadFlags::MOVED_FROM) {
                source = Some(event.cookie());
            }
        }
        assert!(replaced, "no rename onto the installed executable");
    }
}

#[test]
fn pin_uses_the_requested_tag_and_cross_host_download_sends_no_credentials() {
    let f = Release::start("ok", "2.0.0", STANDALONE);
    f.run(PIN, 0);
    let events = f.events();
    assert!(
        events.contains("/download/v1.2.3/SHA256SUMS") && events.contains("\n/sums\n"),
        "{events}"
    );
    assert!(
        events.contains(&f.archive) && !events.contains("/download/v2.0.0/"),
        "{events}"
    );
}

#[test]
fn checksum_failure_precedes_decompression_and_attestation() {
    for case in ["tamper", "wrong-hash", "no-row", "duplicate-row"] {
        let f = Release::new(case);
        let text = f.run(PIN, 1).to_lowercase();
        assert!(
            text.contains("checksum") || text.contains("sha256") || text.contains("sha-256"),
            "{case}: {text}"
        );
        let events = f.events();
        assert!(events.contains("/sums"), "{case}: {events}");
        if matches!(case, "tamper" | "wrong-hash") {
            assert!(events.contains(&f.archive), "{events}");
        }
        assert!(
            !events.contains("gh attestation") && !events.contains("smoke"),
            "{events}"
        );
    }
}

#[test]
fn rejects_traversal_links_missing_and_extra_members_even_after_valid_executable() {
    for case in [
        "escape",
        "link",
        "hardlink",
        "missing",
        "extra",
        "duplicate",
        "bad-header",
        "truncated",
        "trailing",
        "bad-padding",
    ] {
        let f = Release::new(case);
        f.run(PIN, 1);
        let events = f.events();
        assert!(
            events.contains("gh attestation verify") && !events.contains("smoke"),
            "{case}: {events}"
        );
    }
}

#[test]
fn redirect_outside_release_host_allowlist_or_http_downgrade_is_refused() {
    for case in ["off-list", "downgrade"] {
        let f = Release::new(case);
        f.run(PIN, 1);
        let events = f.events();
        assert!(
            events.contains("/SHA256SUMS") && !events.contains("/sums"),
            "{case}: {events}"
        );
        assert!(!events.contains("smoke"));
    }
}

#[test]
fn rejects_untrusted_release_and_oversize_body() {
    for case in ["untrusted", "wrong-root"] {
        let untrusted = Release::new(case);
        untrusted.run(PIN, 1);
        assert!(untrusted.events().is_empty());
    }
    for case in ["loop", "oversize-stream"] {
        let f = Release::new(case);
        f.run(PIN, 1);
        assert!(!f.events().contains(&f.archive));
        assert!(f.events().lines().count() < 10);
    }
    let oversized = Release::new("oversize");
    let text = oversized.run(PIN, 1).to_lowercase();
    assert!(oversized.events().contains("/sums"));
    assert!(
        ["limit", "large", "size"]
            .iter()
            .any(|word| text.contains(word)),
        "{text}"
    );
}

#[test]
fn smoke_failure_or_wrong_version_keeps_the_original_install() {
    for case in ["smoke-fail", "smoke-wrong", "smoke-extra", "smoke-swap"] {
        let f = Release::new(case);
        f.run(PIN, 1);
        assert!(f.events().contains("smoke --version"));
    }
}

#[test]
fn failed_attestation_always_stops_and_unavailable_attestation_requires_a_notice() {
    for case in ["rejected", "absent"] {
        let f = Release::new(case);
        f.run(&["--yes", "--require-attestation"], 1);
        if case == "rejected" {
            f.run(PIN, 1);
            assert_eq!(f.events().matches("gh attestation verify").count(), 2);
        }
        assert!(!f.events().contains("smoke"));
    }
    let f = Release::new("absent");
    let text = f.run(PIN, 0).to_lowercase();
    assert!(
        text.contains("provenance") || text.contains("attestation"),
        "{text}"
    );
    assert!(f.events().contains("smoke --version"));
}

#[test]
fn homebrew_install_delegates_to_brew_and_never_mutates_cellar_directly() {
    let mut f = Release::start("ok", "1.2.3", CELLAR);
    f.link();
    let text = f.run(&["-y"], 0);
    let events = f.events();
    assert_eq!(
        events.lines().next(),
        Some("brew upgrade infiquetra/talaria/talaria"),
        "{events}"
    );
    assert!(
        events.contains("installed --version") && events.contains("/latest"),
        "{events}"
    );
    assert!(!events.contains("/download/") && !events.contains("gh "));
    assert!(
        text.contains("brew upgrade infiquetra/talaria/talaria")
            && text.to_lowercase().contains("tap")
            && text.contains("1.2.3"),
        "{text}"
    );
}

#[test]
fn homebrew_pin_and_required_attestation_refuse_before_brew_or_network() {
    let mut f = Release::start("ok", "1.2.3", CELLAR);
    f.link();
    for args in [PIN, &["--yes", "--require-attestation"]] {
        f.run(args, 2);
        assert_eq!(f.events(), "");
    }
}

#[test]
fn standalone_links_and_unwritable_installs_are_refused() {
    for case in ["link-file", "link-dir", "readonly-dir", "readonly-file"] {
        let mut f = Release::new(case);
        let bin = f.install.parent().unwrap().to_owned();
        match case {
            "link-file" => f.link(),
            "link-dir" => {
                symlink(&bin, f.home.join("alias")).unwrap();
                f.install = f.home.join("alias/talaria");
            }
            "readonly-dir" => fs::set_permissions(&bin, fs::Permissions::from_mode(0o555)).unwrap(),
            _ => fs::set_permissions(&f.install, fs::Permissions::from_mode(0o555)).unwrap(),
        }
        f.run(PIN, 1);
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!f.events().contains("smoke"));
    }
}
