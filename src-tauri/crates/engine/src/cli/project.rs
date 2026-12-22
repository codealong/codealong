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
    /// A second image to use in dark mode when the artwork needs different colors.
    #[arg(long, value_name = "FILE", requires = "picture")]
    dark_picture: Option<String>,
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

fn keep_picture(file: &str) -> Result<String> {
    let path = expand(file);
    if !path.is_file() {
        bail!("There's no picture file at {file}.");
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&path)?.take(attachments::MAX_IMAGE_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    crate::emblems::keep_project_picture(&bytes)
}

pub(super) fn project_icon(c: &mut Client, a: IconArgs, json: bool) -> Result<()> {
    let name = a.project.trim();
    let project = c.cfg()?.projects.iter().find(|p| p.name.trim() == name).cloned()
        .ok_or_else(|| anyhow!("There's no project named {name} in Settings › Projects."))?;
    let picture = if let Some(file) = a.picture {
        Some(keep_picture(&file)?)
    } else if let Some(words) = a.draw {
        if c.app.is_none() {
            bail!("Drawing a project icon needs Codealong's server. Run `codealong server start` to see why it couldn't start.");
        }
        if !json {
            eprintln!("Drawing it. This takes a minute or so.");
        }
        let wait = crate::emblems::DRAW_WAIT.saturating_add(std::time::Duration::from_secs(20));
        Some(c.call_server_typed_within("draw_project_icon", serde_json::json!({ "words": words }), wait)?)
    } else {
        None
    };
    let icon = if picture.is_some() || a.reset {
        let dark_picture = a.dark_picture.as_deref().map(keep_picture).transpose()?;
        let icon = picture.map(|picture| ProjectPicture { picture, dark_picture, monochrome: a.monochrome });
        config::save_project_icon(&project, icon.as_ref())?;
        icon
    } else {
        project.icon
    };
    let kept = |name: &str| attachments::images_dir().join(name);
    let valid = icon.as_ref().filter(|i| i.files().all(attachments::valid_image));
    let path = valid.map(|i| kept(&i.picture));
    let dark_path = valid.and_then(|i| i.dark_picture.as_deref()).map(kept);
    if json {
        return print_json(&serde_json::json!({ "project": project.name, "icon": icon, "path": path, "darkPath": dark_path }));
    }
    match path {
        Some(path) => println!("{name}: {}{}", path.display(), if icon.is_some_and(|i| i.monochrome) { " (text color)" } else { "" }),
        None => println!("{name}: automatic"),
    }
    if let Some(path) = dark_path {
        println!("Dark mode: {}", path.display());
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
        assert!(parse(&["--picture", "day.png", "--dark-picture", "night.png"]).is_ok());
        assert!(parse(&["--dark-picture", "night.png"]).is_err());
        assert!(parse(&["--draw", "a blue sailboat"]).is_ok());
        assert!(parse(&["--reset"]).is_ok());
        assert!(parse(&["--monochrome"]).is_err());
        assert!(parse(&["--picture", "mark.png", "--reset"]).is_err());
        assert!(parse(&["--draw", "a tree", "--picture", "mark.png"]).is_err());
        assert!(parse(&["--draw", "a tree", "--reset"]).is_err());
    }
}
