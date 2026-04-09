use zed_extension_api::{self as zed, LanguageServerId, Result};

const BINARY_NAME: &str = "logos-lsp";
const RELEASE_VERSION: &str = "v0.1.0";

struct LogosExtension;

impl zed::Extension for LogosExtension {
    fn new() -> Self {
        LogosExtension
    }

    fn language_server_command(
        &mut self,
        _language_server_id: &LanguageServerId,
        _worktree: &zed::Worktree,
    ) -> Result<zed::Command> {
        let binary_path = self.binary_path()?;

        Ok(zed::Command {
            command: binary_path,
            args: vec![],
            env: vec![],
        })
    }
}

impl LogosExtension {
    fn binary_path(&self) -> Result<String> {
        let (platform, arch) = zed::current_platform();

        let target = match (platform, arch) {
            (zed::Os::Mac, zed::Architecture::Aarch64) => "aarch64-apple-darwin",
            (zed::Os::Mac, zed::Architecture::X8664) => "x86_64-apple-darwin",
            (zed::Os::Linux, zed::Architecture::Aarch64) => "aarch64-unknown-linux-gnu",
            (zed::Os::Linux, zed::Architecture::X8664) => "x86_64-unknown-linux-gnu",
            _ => return Err(format!("unsupported platform: {platform:?} {arch:?}")),
        };

        let binary_path = format!("{BINARY_NAME}-{RELEASE_VERSION}/{BINARY_NAME}");

        if !std::fs::metadata(&binary_path).map_or(false, |m| m.is_file()) {
            let url = format!(
                "https://github.com/raulsaeed/logos-zed/releases/download/{RELEASE_VERSION}/{BINARY_NAME}-{target}.tar.gz"
            );

            zed::download_file(
                &url,
                &format!("{BINARY_NAME}-{RELEASE_VERSION}"),
                zed::DownloadedFileType::GzipTar,
            )
            .map_err(|e| format!("failed to download {BINARY_NAME}: {e}"))?;

            zed::make_file_executable(&binary_path)
                .map_err(|e| format!("failed to make {BINARY_NAME} executable: {e}"))?;
        }

        Ok(binary_path)
    }
}

zed::register_extension!(LogosExtension);
