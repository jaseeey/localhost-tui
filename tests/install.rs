//! The install script, with stand-ins for the downloads and the machine.

use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

use tempfile::TempDir;

/// Copies what it is asked to download from `releases`, and notes the address.
const CURL: &str = r#"#!/bin/sh
for address; do :; done
echo "$address" >> "$HOME/addresses"
while [ "$1" != -o ]; do shift; done
cp "$HOME/releases/${address##*/}" "$2"
"#;

/// A home folder and the files of a release whose program only prints its version.
struct Machine {
    home: TempDir,
}

impl Machine {
    fn new(processor: &str) -> Machine {
        let machine = Machine { home: tempfile::tempdir().unwrap() };
        machine.write("bin/curl", CURL);
        machine.write("bin/uname", &format!("#!/bin/sh\n[ \"$1\" = -s ] && echo Linux || echo {processor}\n"));
        machine.write("releases/localhost-tui", "#!/bin/sh\necho localhost-tui 1.2.3\n");
        machine.run(
            "cd \"$HOME/releases\" && tar -czf localhost-tui-x86_64-linux.tar.gz localhost-tui \
             && sha256sum *.gz > SHA256SUMS",
        );
        machine
    }

    fn path(&self, name: &str) -> PathBuf {
        self.home.path().join(name)
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, Permissions::from_mode(0o755)).unwrap();
    }

    fn run(&self, script: &str) -> Output {
        let path = format!("{}:/usr/bin:/bin", self.path("bin").display());
        Command::new("sh").args(["-c", script]).env("HOME", self.home.path()).env("PATH", path).output().unwrap()
    }

    /// Runs the script as the README does, through a pipe.
    fn install(&self, arguments: &str) -> Output {
        self.run(&format!("cat '{}/install.sh' | sh -s -- {arguments}", env!("CARGO_MANIFEST_DIR")))
    }

    fn addresses(&self) -> String {
        std::fs::read_to_string(self.path("addresses")).unwrap_or_default()
    }
}

#[test]
fn installs_the_latest_release_over_an_older_one() {
    let machine = Machine::new("x86_64");
    machine.write(".local/bin/localhost-tui", "old");

    let output = machine.install("");

    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success() && text.contains("Installed localhost-tui 1.2.3"), "{output:?}");
    assert!(text.contains("isn't on your PATH"), "{text}");
    let latest = "https://github.com/jaseeey/localhost-tui/releases/latest/download";
    let expected = format!("{latest}/localhost-tui-x86_64-linux.tar.gz\n{latest}/SHA256SUMS\n");
    assert_eq!(machine.addresses(), expected);
    assert_eq!(std::fs::read_dir(machine.path(".local/bin")).unwrap().count(), 1);
}

#[test]
fn installs_the_release_asked_for() {
    let machine = Machine::new("x86_64");

    assert!(machine.install("v1.2.3").status.success());

    assert!(machine.addresses().contains("/releases/download/v1.2.3/localhost-tui-x86_64-linux.tar.gz"));
}

#[test]
fn keeps_the_old_program_when_the_download_is_bad() {
    for (file, problem) in [("localhost-tui-x86_64-linux.tar.gz", "checksum is wrong"), ("SHA256SUMS", "checksum")] {
        let machine = Machine::new("x86_64");
        machine.write(".local/bin/localhost-tui", "old");
        machine.write(&format!("releases/{file}"), "not what was released");

        let output = machine.install("");

        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(problem), "{output:?}");
        assert_eq!(std::fs::read_to_string(machine.path(".local/bin/localhost-tui")).unwrap(), "old");
    }
}

#[test]
fn says_when_there_is_no_release_to_download() {
    let machine = Machine::new("x86_64");
    std::fs::remove_dir_all(machine.path("releases")).unwrap();

    let output = machine.install("");

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("couldn't download https://"), "{output:?}");
}

#[test]
fn names_a_tool_that_is_missing() {
    let machine = Machine::new("x86_64");
    machine.run("ln -s \"$(command -v tar)\" \"$HOME/bin/tar\"");

    let script = format!("PATH=\"$HOME/bin\" /bin/sh '{}/install.sh'", env!("CARGO_MANIFEST_DIR"));
    let output = machine.run(&script);

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("needs sha256sum"), "{output:?}");
    assert_eq!(machine.addresses(), "");
}

#[test]
fn refuses_a_processor_without_a_download() {
    let machine = Machine::new("aarch64");

    let output = machine.install("");

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("no download for aarch64"), "{output:?}");
    assert_eq!(machine.addresses(), "");
}
