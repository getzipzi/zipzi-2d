//! Read-only SDK discovery. Never contact a running Editor or start the updater.
use std::ffi::OsString;
use zipzi_contract::protocol::CONTRACT;

pub(crate) const VERSION: &str = env!("ZIPZI_PYTHON_VERSION");
pub(crate) const PYTHON: &str = env!("ZIPZI_PYTHON_REQUIRES");
pub(crate) const CONNECT: &str = concat!(
    "python -m pip install zipzi==",
    env!("ZIPZI_PYTHON_VERSION")
);
pub(crate) const LOCAL: &str = concat!(
    "python -m pip install zipzi-native==",
    env!("ZIPZI_PYTHON_VERSION")
);
const GUIDE: &str =
    include_str!("../../zipzi-python/client/python/zipzi/docs/getting-started.md");
// The generic guide targets the latest alpha. Use the Editor's matching release.
pub(crate) fn guide() -> String {
    GUIDE
        .replace("python -m pip install --pre zipzi-native", LOCAL)
        .replace("python -m pip install --pre zipzi", CONNECT)
}

const HELP: &str = "Usage: zipzi-editor [--no-window] [--] [PROJECT ...]
       zipzi-editor --sdk-info [--json]
       zipzi-editor --sdk-docs

  --no-window        Start a background host
  --sdk-info         Show Python SDK setup and exit (--json for agents)
  --sdk-docs         Print the bundled Python quickstart and exit
  -h, --help         Show this help and exit";

fn info() -> String {
    format!(
        "Zipzi Editor {} ({CONTRACT})\nPython SDK {VERSION} · CPython {PYTHON}\n\nConnected (zipzi.connect(), running Editor):\n  {CONNECT}\nLocal (zipzi.local(), no Editor needed):\n  {LOCAL}\n\nRead the offline guide with --sdk-docs. Inspect APIs with zipzi.describe('Session.query').format().",
        env!("CARGO_PKG_VERSION")
    )
}

fn json() -> String {
    serde_json::json!({
        "editor_version": env!("CARGO_PKG_VERSION"),
        "protocol": CONTRACT,
        "sdk": {
            "version": VERSION, "requires_python": PYTHON, "implementation": "CPython",
            "connected": {"package":"zipzi","install":CONNECT,"entrypoint":"zipzi.connect()","auto_discovery":true},
            "local": {"package":"zipzi-native","install":LOCAL,"entrypoint":"zipzi.local()"}
        },
        "documentation": {"quickstart_flag":"--sdk-docs","guide":"zipzi/docs/guide.md",
            "recipes":"zipzi.docs.recipes","describe":"zipzi.describe('Session.query').format()"}
    }).to_string()
}

pub(super) fn query(
    mut args: impl Iterator<Item = OsString>,
) -> Option<Result<String, &'static str>> {
    let flag = args.next()?;
    let flag = flag.to_str()?;
    if !matches!(flag, "-h" | "--help" | "--sdk-info" | "--sdk-docs") {
        return None;
    }
    let invalid = Some(Err("Invalid discovery arguments. Use --help for usage."));
    let extra = args.next();
    if args.next().is_some() {
        return invalid;
    }
    Some(Ok(match (flag, extra.as_deref()) {
        ("--help" | "-h", None) => HELP.into(),
        ("--sdk-info", None) => info(),
        ("--sdk-info", Some(value)) if value == "--json" => json(),
        ("--sdk-docs", None) => format!("{}\n\n{}", info(), guide()),
        _ => return invalid,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovery_is_standalone() {
        let run = |args: &[&str]| query(args.iter().map(OsString::from));
        assert!(run(&["--", "--help"]).is_none());
        assert!(run(&["--no-window"]).is_none());
        assert!(run(&["--sdk-info", "file.zipzi"]).unwrap().is_err());
        assert!(run(&["--sdk-docs", "--json"]).unwrap().is_err());
        let raw = run(&["--sdk-info", "--json"]).unwrap().unwrap();
        let data: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(data["sdk"]["connected"]["install"], CONNECT);
        assert_eq!(data["sdk"]["local"]["install"], LOCAL);
        assert!(
            run(&["--sdk-docs"])
                .unwrap()
                .unwrap()
                .contains("zipzi.local()")
        );
    }
}
