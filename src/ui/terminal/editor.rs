//! Resolve the local editor preference into a PTY command.

use std::path::Path;

use apphost::Launch;

pub fn launch(preferred: &str, path: &Path, line: Option<u32>) -> Result<Launch, String> {
    let preferred = preferred.trim();
    let mut launch = if preferred.is_empty() || preferred.eq_ignore_ascii_case("auto") {
        ["VISUAL", "EDITOR"]
            .into_iter()
            .filter_map(|name| std::env::var(name).ok())
            .find_map(|value| Launch::parse(&value))
            .or_else(|| {
                let path = std::env::var_os("PATH")?;
                ["micro", "nano", "nvim", "vim", "vi"]
                    .into_iter()
                    .find(|name| {
                        let file = if cfg!(windows) { format!("{name}.exe") } else { (*name).to_owned() };
                        std::env::split_paths(&path).any(|dir| dir.join(&file).is_file())
                    })
                    .and_then(Launch::parse)
            })
            .ok_or("Choose an installed terminal editor in Settings > Editor.")?
    } else {
        Launch::parse(preferred).ok_or("Enter an editor executable in Settings > Editor.")?
    };
    let path = std::path::absolute(path).map_err(|error| error.to_string())?;
    let name = super::pty::shell_short_name(&launch.program).to_ascii_lowercase();
    if let Some(line) = line.filter(|line| *line > 0) {
        match name.as_str() {
            "micro" => launch.args.push(format!("-startpos={line},1")),
            "nano" | "nvim" | "vim" | "vi" => launch.args.push(format!("+{line}")),
            _ => {}
        }
    }
    launch.args.push(path.to_string_lossy().into_owned());
    launch.cwd = path.parent().map(Path::to_path_buf);
    Ok(launch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_program_and_file_are_independent_arguments() {
        let path = Path::new("an example & draft.rs");
        let launch = launch(r#""editor folder/vim" -n"#, path, Some(12)).unwrap();
        assert_eq!(launch.program, "editor folder/vim");
        assert_eq!(launch.args[..2], ["-n", "+12"]);
        assert_eq!(Path::new(&launch.args[2]), std::path::absolute(path).unwrap());
    }
}
