//! A project's local picture. A new one goes in config.toml only after it was made and kept.

use super::*;
use crate::config::{self, ProjectPicture};

#[derive(Subcommand, Debug)]
pub(super) enum ProjectCmd {
    /// Show a project's chosen icon, set one from a file or have the account that draws emblems draw a new one. This computer only. Without a choice Codealong shows its usual GitHub avatar or fallback.
    Icon(IconArgs),
}

#[derive(Args, Debug)]
pub(super) struct IconArgs {
    /// The project name in Settings › Projects.
    project: String,
    /// Keep a small copy of a PNG (also JPEG, GIF or WebP on macOS). Transparency is preserved.
    #[arg(long, value_name = "FILE", conflicts_with_all = ["draw", "reset"])]
    picture: Option<String>,
    /// Draw a new icon from these words alone. Uses an image turn and waits for the result.
    #[arg(long, value_name = "DESCRIPTION", conflicts_with = "reset")]
    draw: Option<String>,
    /// Show a transparent mark in the text color, in light and dark mode.
    #[arg(long, requires = "picture")]
    monochrome: bool,
    /// Go back to the automatic icon.
    #[arg(long)]
    reset: bool,
}

pub(super) fn project_icon(c: &mut Client, a: IconArgs, json: bool) -> Result<()> {
    let name = a.project.trim();
    let project = c.cfg()?.projects.iter().find(|p| p.name.trim() == name).cloned()
        .ok_or_else(|| anyhow!("There's no project named {name} in Settings › Projects."))?;
    let picture = if let Some(file) = a.picture {
        let path = expand(&file);
        if !path.is_file() {
            bail!("There's no picture file at {file}.");
        }
        let mut bytes = Vec::new();
        std::fs::File::open(&path)?.take(attachments::MAX_IMAGE_BYTES as u64 + 1).read_to_end(&mut bytes)?;
        Some(crate::emblems::keep_project_picture(&bytes)?)
    } else if let Some(words) = a.draw {
        let wait = crate::emblems::DRAW_WAIT.saturating_add(std::time::Duration::from_secs(20));
        Some(c.call_server_typed_within("draw_project_icon", serde_json::json!({ "words": words }), wait)?)
    } else {
        None
    };
    let icon = if picture.is_some() || a.reset {
        let icon = picture.map(|picture| ProjectPicture { picture, monochrome: a.monochrome });
        config::save_project_icon(&project, icon.as_ref())?;
        icon
    } else {
        project.icon
    };
    let path = icon.as_ref().filter(|i| attachments::valid_image(&i.picture)).map(|i| attachments::images_dir().join(&i.picture));
    if json {
        return print_json(&serde_json::json!({ "project": project.name, "icon": icon, "path": path }));
    }
    match path {
        Some(path) => println!("{name}: {}{}", path.display(), if icon.is_some_and(|i| i.monochrome) { " (text color)" } else { "" }),
        None => println!("{name}: automatic"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_icon_takes_one_source_or_shows_the_current_choice() {
        let parse = |more: &[&str]| Cli::try_parse_from(["codealong", "project", "icon", "Northwind"].into_iter().chain(more.iter().copied()));
        assert!(parse(&[]).is_ok());
        assert!(parse(&["--picture", "mark.png", "--monochrome"]).is_ok());
        assert!(parse(&["--draw", "a blue sailboat"]).is_ok());
        assert!(parse(&["--reset"]).is_ok());
        assert!(parse(&["--monochrome"]).is_err());
        assert!(parse(&["--picture", "mark.png", "--reset"]).is_err());
        assert!(parse(&["--draw", "a tree", "--picture", "mark.png"]).is_err());
        assert!(parse(&["--draw", "a tree", "--reset"]).is_err());
    }
}
