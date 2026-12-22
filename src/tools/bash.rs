use std::time::Duration;

use rig::tool::{Tool, ToolContext};
use serde::Deserialize;
use serde_json::json;

use super::ToolError;

const TIMEOUT_SECS: u64 = 30;
const MAX_BYTES: usize = 8000;

#[derive(Debug, Deserialize)]
pub struct BashArgs {
    pub command: String,
}

#[derive(Debug)]
pub struct BashTool;

impl Tool for BashTool {
    const NAME: &'static str = "bash";
    type Args = BashArgs;
    type Output = String;
    type Error = ToolError;

    fn description(&self) -> String {
        "Run a shell command via `sh -c` in the project directory. 30s timeout. Stdout and stderr are combined and truncated to 8000 bytes. Unrestricted.".to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "command": { "type": "string", "description": "Shell command to run" }
            },
            "required": ["command"]
        })
    }

    async fn call(&self, _ctx: &mut ToolContext, args: Self::Args) -> Result<String, ToolError> {
        let child = tokio::process::Command::new("sh")
            .arg("-c")
            .arg(&args.command)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| ToolError(format!("bash spawn: {e}")))?;

        let output =
            tokio::time::timeout(Duration::from_secs(TIMEOUT_SECS), child.wait_with_output())
                .await
                .map_err(|_| {
                    ToolError(format!(
                        "bash: timed out after {TIMEOUT_SECS}s: {}",
                        args.command
                    ))
                })?
                .map_err(|e| ToolError(format!("bash wait: {e}")))?;

        let mut combined = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !stderr.is_empty() {
            if !combined.is_empty() && !combined.ends_with('\n') {
                combined.push('\n');
            }
            combined.push_str("[stderr]\n");
            combined.push_str(&stderr);
        }

        let mut note = String::new();
        if combined.len() > MAX_BYTES {
            let cut = combined.floor_char_boundary(MAX_BYTES);
            combined.truncate(cut);
            note = format!(" [truncated to {cut} bytes]");
        }

        Ok(format!(
            "exit: {}{note}\n{combined}",
            output
                .status
                .code()
                .map_or("signal".to_string(), |c| c.to_string())
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn truncates_multibyte_output_at_char_boundary() {
        let cmd = format!(
            "printf '%s' \"{}{}\"",
            "a".repeat(MAX_BYTES - 1),
            "\u{1f600}".repeat(10)
        );
        let mut ctx = ToolContext::new();
        let out = BashTool
            .call(&mut ctx, BashArgs { command: cmd })
            .await
            .unwrap();
        assert!(
            out.starts_with("exit: 0 [truncated to 7999 bytes]"),
            "got: {:.80}",
            out
        );
        let body = out.split_once('\n').unwrap().1;
        assert_eq!(body.matches('a').count(), MAX_BYTES - 1);
        assert!(!out.contains('\u{1f600}'));
    }
}
