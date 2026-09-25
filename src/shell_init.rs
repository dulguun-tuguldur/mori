// ABOUTME: Generates shell code that binds a key to mori (`mori init zsh`).
// ABOUTME: The widget runs `mori pick` and runs the chosen ssh command so it lands in shell history.

use anyhow::bail;

pub const DEFAULT_KEY: &str = "^g";

/// zsh code defining a `mori-widget` zle widget bound to `key` (bindkey notation, e.g. "^g").
pub fn zsh(key: &str) -> anyhow::Result<String> {
    if key.is_empty() || key.contains(['\'', '\n']) {
        bail!("{key:?} can't be used as a zsh bindkey key");
    }
    Ok(format!(
        r#"# mori keybinding for zsh. Load it from ~/.zshrc with:
#   eval "$(mori init zsh)"
mori-widget() {{
  local cmd
  # The words already typed become the query. The TUI draws on /dev/tty;
  # stdout carries only the chosen command. Esc makes mori exit non-zero.
  cmd="$(command mori pick -- ${{=BUFFER}} </dev/tty)" || {{ zle reset-prompt; return 0; }}
  BUFFER="$cmd"
  zle reset-prompt
  zle accept-line
}}
zle -N mori-widget
bindkey '{key}' mori-widget
"#
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binds_the_requested_key() {
        let script = zsh("^o").unwrap();
        assert!(script.contains("zle -N mori-widget\n"));
        assert!(script.ends_with("bindkey '^o' mori-widget\n"));
        assert!(script.contains("command mori pick -- ${=BUFFER} </dev/tty"));
    }

    #[test]
    fn default_key_is_ctrl_g() {
        assert!(
            zsh(DEFAULT_KEY)
                .unwrap()
                .contains("bindkey '^g' mori-widget")
        );
    }

    #[test]
    fn rejects_keys_that_would_break_the_script() {
        assert!(zsh("").is_err());
        assert!(zsh("^g' ; rm -rf ~ '").is_err());
        assert!(zsh("a\nb").is_err());
    }
}
