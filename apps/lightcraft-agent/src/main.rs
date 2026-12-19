//! `lightcraft` in an agent's shell: the photo library the person has open in the LightCraft window, for the agent beside
//! them.
//!
//! Every command acts on the open window; there is no library without one. Edits show in the person's window at once and go
//! into the undo history they share. The commands are the ones `clatch.json` declares, so a launcher can allow each on its
//! own.

#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod args;
mod window;

use std::io::Write as _;
use std::path::Path;

use args::{Args, photo_id};
use serde_json::{Map, Value, json};
use window::Window;

const HELP: &str = "\
lightcraft: work on the photos open in the LightCraft window, beside the person

Edits appear in the window at once and share its undo history. They are kept in the library as they are made; original
files are never changed. `export` writes a finished picture.

usage: lightcraft <command> [arguments]

  status                          the view, the photo in front, the selection and what undo would take back
  photos [--search TEXT] [--rating N] [--flag pick|reject|none] [--limit 50] [--offset 0]
                                  the photos in view, or the matching ones of the library, with their ids
  show <id>...                    select photos in the window and show the first one large
  show grid                       go back to the grid
  info [id]                       a photo's file, camera, rating, keywords, edits and history
  look [id] [--size 1200] [--out file.png] [--window]
                                  the photo as edited (--window: the whole app window) as a picture; prints the PNG's path
  controls [section]              the develop sliders with their ranges and the active photo's values
  set <control=value>... [--photo id]
                                  set sliders, such as light.exposure=0.5; += and -= move from the current value
  auto [--photo id]               auto tone and colour for the selected photos
  reset [--photo id]              put the selected photos back as they were imported
  preset [name|id] [--amount 100] the presets, or apply one to the selected photos
  rate <0-5|pick|reject|unflag> [--photo id]
                                  stars or flag for the selected photos
  tag [keyword]... [--remove] [--title TEXT] [--caption TEXT] [--photo id]
                                  keywords, title and caption of the selected photos
  import <file|folder>...         add photos to the library; the files stay where they are
  export <file|folder> [--photo id] [--size N] [--quality 90] [--format jpg|png|tif|webp]
                                  write the selected photos as finished pictures (--size: long edge in pixels)
  undo                            take back the last change, yours or the person's; prints what it was
  redo                            make the undone change again
  tools [word]                    every other LightCraft command, or the ones about a word
  do <command> [key=value]...     run one of them, such as `do crop.aspect aspect=4x5`

--photo selects that photo in the window first; it may be given more than once.
";

fn main() {
    let code = match run(std::env::args().skip(1)) {
        Ok(text) => {
            // A reader that stopped early (`| head`) is no failure.
            let _ = writeln!(std::io::stdout().lock(), "{}", text.trim_end());
            0
        }
        Err(why) => {
            let _ = writeln!(std::io::stderr().lock(), "lightcraft: {why}");
            1
        }
    };
    std::process::exit(code);
}

fn run(mut argv: impl Iterator<Item = String>) -> Result<String, String> {
    let command = argv.next().unwrap_or_default();
    if matches!(command.as_str(), "" | "-h" | "--help" | "help") {
        return Ok(HELP.into());
    }
    // `do` takes its own words: `do app.export --help` and `do develop.set values={...}` are passed on as they are.
    if command == "do" {
        return run_command(argv.collect());
    }
    let mut args = Args::parse(argv)?;
    if args.help {
        return Ok(HELP.into());
    }
    match command.as_str() {
        "status" => {
            args.finish()?;
            status(&mut Window::connect()?)
        }
        "photos" => photos(args),
        "show" => show(args),
        "info" => {
            let id = args.next_if_any().map(|id| photo_id(&id)).transpose()?;
            args.finish()?;
            info(&mut Window::connect()?, id)
        }
        "look" => look(args),
        "controls" => {
            let section = args.next_if_any();
            args.finish()?;
            controls(&mut Window::connect()?, section.as_deref())
        }
        "set" => set(args),
        "auto" => simple(args, "develop.auto", "auto settings applied"),
        "reset" => simple(args, "develop.reset", "edits reset"),
        "preset" => preset(args),
        "rate" => rate(args),
        "tag" => tag(args),
        "import" => import(args),
        "export" => export(args),
        "undo" => {
            args.finish()?;
            step(&mut Window::connect()?, "edit.undo", "undo", "undid")
        }
        "redo" => {
            args.finish()?;
            step(&mut Window::connect()?, "edit.redo", "redo", "redid")
        }
        "tools" => {
            let word = args.next_if_any().map(|w| w.to_lowercase());
            args.finish()?;
            tools(&mut Window::connect()?, word.as_deref())
        }
        _ => Err(format!("unknown command {command:?}: see `lightcraft --help`")),
    }
}

/// Selects `ids` in the window when any were given.
fn select(window: &mut Window, ids: &[u64]) -> Result<(), String> {
    if !ids.is_empty() {
        window.run("library.select", json!({ "ids": ids }))?;
    }
    Ok(())
}

/// The window's state, the active photo and the selection.
fn status(window: &mut Window) -> Result<String, String> {
    let state = window.run("library.state", json!({}))?;
    let ui = window.call("ui.inspect", json!({}))?;
    let active = match ui["active"].as_u64() {
        Some(id) => window.run("photo.inspect", json!({ "id": id })).map(|photo| summary(&photo))?,
        None => Value::Null,
    };
    let selected = ui["selection"].as_array().map_or(0, Vec::len);
    Ok(pretty(&json!({
        "view": ui["ui"]["view"],
        "showing": state["sourceLabel"],
        "photos_in_view": state["visibleCount"],
        "active_photo": active,
        "selected": ui["selection"],
        "selected_count": selected,
        "undo": state["undo"],
        "redo": state["redo"],
        "message": ui["status"],
    })))
}

/// A photo as one line of `photos`.
fn line(photo: &Value) -> String {
    let stars = "*".repeat(usize::try_from(photo["rating"].as_u64().unwrap_or(0).min(5)).unwrap_or(0));
    let flag = match photo["flag"].as_str() {
        Some("pick") => " pick",
        Some("reject") => " reject",
        _ => "",
    };
    let edited = if photo["edited"] == json!(true) { " edited" } else { "" };
    let taken = photo["captured"].as_str().map(|t| format!("  {t}")).unwrap_or_default();
    format!("{}  {}{taken}  {stars}{flag}{edited}", photo["id"], photo["fileName"].as_str().unwrap_or_default()).trim_end().to_string()
}

fn photos(mut args: Args) -> Result<String, String> {
    let search = args.option("search");
    let rating = args.number("rating")?;
    let flag = args.option("flag").map(|f| flag_name(&f)).transpose()?;
    let limit = args.number("limit")?.unwrap_or(50);
    let offset = args.number("offset")?.unwrap_or(0);
    args.finish()?;
    let mut params = json!({ "limit": limit, "offset": offset });
    let mut filter = Map::new();
    if let Some(search) = search {
        filter.insert("text".into(), json!(search));
    }
    if let Some(rating) = rating {
        filter.insert("rating".into(), json!(rating.min(5)));
    }
    if let Some(flag) = flag {
        filter.insert("flags".into(), json!([flag]));
    }
    if !filter.is_empty() {
        params["filter"] = Value::Object(filter);
    }
    let found = Window::connect()?.run("catalog.query", params)?;
    let listed: Vec<String> = found["photos"].as_array().into_iter().flatten().map(line).collect();
    let total = found["total"].as_u64().unwrap_or(0);
    if listed.is_empty() {
        return Ok(format!("no photos here ({total} in all)"));
    }
    Ok(format!("{}\n({} of {total}; --offset {} for more)", listed.join("\n"), listed.len(), offset + listed.len() as u64))
}

fn show(mut args: Args) -> Result<String, String> {
    let first = args.next("a photo id, or `grid`")?;
    if first == "grid" {
        args.finish()?;
        Window::connect()?.call("ui.set", json!({ "view": "photoGrid" }))?;
        return Ok("showing the grid".into());
    }
    let mut ids = vec![photo_id(&first)?];
    for id in args.rest() {
        ids.push(photo_id(&id)?);
    }
    args.finish()?;
    let mut window = Window::connect()?;
    select(&mut window, &ids)?;
    window.call("ui.set", json!({ "view": "detail" }))?;
    Ok(format!("showing photo {first} ({} selected)", ids.len()))
}

/// The parts of `photo.inspect` that say which photo it is.
fn summary(photo: &Value) -> Value {
    json!({
        "id": photo["id"], "name": photo["file_name"], "width": photo["width"], "height": photo["height"],
        "rating": photo["rating"], "flag": photo["flag"],
    })
}

fn info(window: &mut Window, id: Option<u64>) -> Result<String, String> {
    let params = id.map_or_else(|| json!({}), |id| json!({ "id": id }));
    let mut photo = window.run("photo.inspect", params)?;
    // The settings are long and `controls` says them better; what was done is in the history.
    if let Some(photo) = photo.as_object_mut() {
        photo.remove("develop");
        photo.remove("versions");
        photo.retain(|_, value| !value.is_null());
    }
    if let Some(meta) = photo["meta"].as_object_mut() {
        meta.retain(|_, value| !(value.is_null() || value.as_str() == Some("") || value.as_array().is_some_and(Vec::is_empty)));
    }
    Ok(pretty(&photo))
}

fn look(mut args: Args) -> Result<String, String> {
    let id = args.next_if_any().map(|id| photo_id(&id)).transpose()?;
    let size = args.number("size")?.unwrap_or(1200).clamp(64, 4096);
    let out = args.option("out");
    let of_window = args.flag("window");
    args.finish()?;
    let path = match out {
        Some(out) => new_file(&out)?,
        None => picture_path()?,
    };
    let mut window = Window::connect()?;
    if of_window {
        if id.is_some() {
            return Err("--window shows the window as it is; `lightcraft show <id>` first".into());
        }
        window.call("ui.screenshot", json!({ "path": path }))?;
    } else {
        let mut params = json!({ "size": size, "path": path });
        if let Some(id) = id {
            params["id"] = json!(id);
        }
        window.call("ui.render", params)?;
    }
    Ok(path)
}

/// A free name in the temporary folder.
fn picture_path() -> Result<String, String> {
    let dir = std::env::temp_dir().join("lightcraft-look");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    Ok(dir.join(format!("look-{now}-{}.png", std::process::id())).to_string_lossy().into_owned())
}

/// The whole path of a file that must not be there yet.
fn new_file(path: &str) -> Result<String, String> {
    let path = absolute(path)?;
    if Path::new(&path).exists() {
        return Err(format!("{path} is there already: name a new file"));
    }
    Ok(path)
}

fn controls(window: &mut Window, section: Option<&str>) -> Result<String, String> {
    let params = section.map_or_else(|| json!({}), |section| json!({ "section": section }));
    let found = window.run("develop.controls", params)?;
    let mut text = String::new();
    for control in found.as_array().into_iter().flatten() {
        text.push_str(&format!(
            "{} = {}   ({} to {}; {})\n",
            control["id"].as_str().unwrap_or_default(),
            control["value"],
            control["min"],
            control["max"],
            control["label"].as_str().unwrap_or_default(),
        ));
    }
    if text.is_empty() {
        return Err("no sliders in that section: `lightcraft controls` lists them all".into());
    }
    Ok(text)
}

/// One `control=value` of `set`: the slider, and a value or a move from the current one.
#[derive(Debug, PartialEq)]
struct Change {
    control: String,
    amount: f64,
    relative: bool,
}

fn change(text: &str) -> Result<Change, String> {
    let bad = || format!("{text:?} is not control=value, control+=value or control-=value");
    let (control, value) = text.split_once('=').ok_or_else(bad)?;
    let (control, sign, relative) = match (control.strip_suffix('+'), control.strip_suffix('-')) {
        (Some(control), _) => (control, 1.0, true),
        (None, Some(control)) => (control, -1.0, true),
        (None, None) => (control, 1.0, false),
    };
    let amount: f64 = value.trim().parse().map_err(|_| bad())?;
    if control.is_empty() || !amount.is_finite() {
        return Err(bad());
    }
    Ok(Change { control: control.trim().into(), amount: amount * sign, relative })
}

fn set(mut args: Args) -> Result<String, String> {
    let ids = args.photos()?;
    let changes: Vec<Change> = args.rest().iter().map(|text| change(text)).collect::<Result<_, _>>()?;
    args.finish()?;
    if changes.is_empty() {
        return Err("missing control=value: `lightcraft controls` lists the sliders".into());
    }
    let mut window = Window::connect()?;
    select(&mut window, &ids)?;
    let current = if changes.iter().any(|c| c.relative) { window.run("develop.controls", json!({}))? } else { Value::Null };
    let mut values = Map::new();
    for change in &changes {
        let mut amount = change.amount;
        if change.relative {
            let control = current.as_array().into_iter().flatten().find(|c| c["id"] == json!(change.control));
            let control = control.ok_or_else(|| format!("there is no slider {:?}", change.control))?;
            let (min, max) = (control["min"].as_f64().unwrap_or(f64::MIN), control["max"].as_f64().unwrap_or(f64::MAX));
            amount = (control["value"].as_f64().unwrap_or(0.0) + amount).clamp(min, max.max(min));
        }
        values.insert(change.control.clone(), json!(amount));
    }
    window.run("develop.set", json!({ "values": values }))?;
    let now = window.run("develop.controls", json!({}))?;
    let set: Vec<String> = now
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["id"].as_str().is_some_and(|id| values.contains_key(id)))
        .map(|c| format!("{} = {}", c["id"].as_str().unwrap_or_default(), c["value"]))
        .collect();
    Ok(set.join("\n"))
}

/// A command on the selected photos that takes nothing else.
fn simple(mut args: Args, command: &str, done: &str) -> Result<String, String> {
    let ids = args.photos()?;
    args.finish()?;
    let mut window = Window::connect()?;
    select(&mut window, &ids)?;
    window.run(command, json!({}))?;
    Ok(done.into())
}

fn preset(mut args: Args) -> Result<String, String> {
    let ids = args.photos()?;
    let amount = args.number("amount")?;
    let wanted = args.next_if_any();
    args.finish()?;
    let mut window = Window::connect()?;
    let list = window.run("presets.list", json!({}))?;
    let presets: Vec<&Value> = list.as_array().into_iter().flatten().collect();
    let Some(wanted) = wanted else {
        let lines: Vec<String> = presets.iter().map(|p| format!("{}  {} / {}", text(&p["id"]), text(&p["group"]), text(&p["name"]))).collect();
        return Ok(lines.join("\n"));
    };
    let preset = find_preset(&presets, &wanted)?;
    select(&mut window, &ids)?;
    let mut params = json!({ "id": preset["id"] });
    if let Some(amount) = amount {
        params["amount"] = json!(amount);
    }
    window.run("preset.apply", params)?;
    Ok(format!("applied {} / {}", text(&preset["group"]), text(&preset["name"])))
}

/// The preset with that id, else the one with that name.
fn find_preset<'a>(presets: &[&'a Value], wanted: &str) -> Result<&'a Value, String> {
    if let Some(preset) = presets.iter().find(|p| p["id"] == json!(wanted)) {
        return Ok(preset);
    }
    let named: Vec<&&Value> = presets.iter().filter(|p| text(&p["name"]).eq_ignore_ascii_case(wanted)).collect();
    match named.as_slice() {
        [one] => Ok(**one),
        [] => Err(format!("no preset {wanted:?}: `lightcraft preset` lists them")),
        several => {
            let ids: Vec<String> = several.iter().map(|p| text(&p["id"])).collect();
            Err(format!("several presets are called {wanted:?}: use an id ({})", ids.join(", ")))
        }
    }
}

fn flag_name(text: &str) -> Result<&'static str, String> {
    match text {
        "pick" => Ok("pick"),
        "reject" => Ok("reject"),
        "none" | "unflag" => Ok("none"),
        _ => Err(format!("{text:?} is not pick, reject or none")),
    }
}

fn rate(mut args: Args) -> Result<String, String> {
    let ids = args.photos()?;
    let what = args.next("a rating 0-5, pick, reject or unflag")?;
    args.finish()?;
    let (command, params) = match what.parse::<u64>() {
        Ok(stars) if stars <= 5 => ("photo.rate", json!({ "rating": stars })),
        _ => ("photo.flag", json!({ "flag": flag_name(&what)? })),
    };
    let mut window = Window::connect()?;
    select(&mut window, &ids)?;
    window.run(command, params)?;
    Ok(format!("marked {what}"))
}

fn tag(mut args: Args) -> Result<String, String> {
    let ids = args.photos()?;
    let remove = args.flag("remove");
    let title = args.option("title");
    let caption = args.option("caption");
    let keywords = args.rest();
    args.finish()?;
    let mut params = Map::new();
    if !keywords.is_empty() {
        params.insert(if remove { "removeKeywords" } else { "addKeywords" }.into(), json!(keywords));
    }
    if let Some(title) = title {
        params.insert("title".into(), json!(title));
    }
    if let Some(caption) = caption {
        params.insert("caption".into(), json!(caption));
    }
    if params.is_empty() {
        return Err("give keywords, --title or --caption".into());
    }
    let mut window = Window::connect()?;
    select(&mut window, &ids)?;
    window.run("photo.setMeta", Value::Object(params))?;
    Ok("saved".into())
}

fn import(mut args: Args) -> Result<String, String> {
    let paths: Vec<String> = args.rest().iter().map(|path| absolute(path)).collect::<Result<_, _>>()?;
    args.finish()?;
    if paths.is_empty() {
        return Err("name a file or folder".into());
    }
    if let Some(missing) = paths.iter().find(|path| !Path::new(path).exists()) {
        return Err(format!("{missing} is not there"));
    }
    let result = Window::connect()?.run("library.import", json!({ "paths": paths }))?;
    Ok(pretty(&result))
}

fn export(mut args: Args) -> Result<String, String> {
    let ids = args.photos()?;
    let size = args.number("size")?;
    let quality = args.number("quality")?;
    let format = args.option("format");
    let target = args.next("a file or folder to write to")?;
    args.finish()?;
    let target = absolute(&target)?;
    let path = Path::new(&target);
    let mut params = Map::new();
    // A name with a picture's extension is the file to write; anything else is a folder.
    let picture = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["jpg", "jpeg", "png", "tif", "tiff", "webp", "avif", "jxl", "dng"].contains(&e.to_ascii_lowercase().as_str()));
    if picture {
        new_file(&target)?;
        params.insert("path".into(), json!(target));
    } else {
        params.insert("dir".into(), json!(target));
    }
    if let Some(size) = size {
        params.insert("longEdge".into(), json!(size));
    }
    if let Some(quality) = quality {
        params.insert("quality".into(), json!(quality));
    }
    if let Some(format) = format {
        params.insert("format".into(), json!(format));
    }
    let mut window = Window::connect()?;
    select(&mut window, &ids)?;
    let result = window.run("app.export", Value::Object(params))?;
    let written: Vec<String> = result["files"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|file| match file["error"].as_str() {
            Some(error) => format!("failed: {} {error}", text(&file["file"])),
            None => text(&file["path"]),
        })
        .collect();
    Ok(if written.is_empty() { pretty(&result) } else { written.join("\n") })
}

/// Undo or redo, saying which step it was.
fn step(window: &mut Window, command: &str, next: &str, done: &str) -> Result<String, String> {
    let label = window.run("library.state", json!({}))?[next].as_str().map(str::to_string);
    let label = label.ok_or_else(|| format!("there is nothing to {next}"))?;
    window.run(command, json!({}))?;
    Ok(format!("{done}: {label}"))
}

fn tools(window: &mut Window, word: Option<&str>) -> Result<String, String> {
    let list = window.call("engine.commands", json!({}))?;
    let mut text_out = String::new();
    for command in list.as_array().into_iter().flatten() {
        let (id, label) = (text(&command["id"]), text(&command["label"]));
        if word.is_some_and(|word| !id.to_lowercase().contains(word) && !label.to_lowercase().contains(word)) {
            continue;
        }
        // Without a word the list is long: each line stays short.
        let params = command["params"].as_str().unwrap_or_default();
        let params = if word.is_some() { params.to_string() } else { String::new() };
        text_out.push_str(&format!("{id}  {label}  {params}\n"));
    }
    if text_out.is_empty() {
        return Err("no command is about that: `lightcraft tools` lists them all".into());
    }
    Ok(text_out)
}

/// `key=value` words and JSON objects as a command's parameters; files and folders made whole.
fn command_params(words: &[String]) -> Result<Map<String, Value>, String> {
    let mut params = Map::new();
    for word in words {
        match word.split_once('=') {
            Some((key, value)) if !word.starts_with('{') => {
                params.insert(key.into(), serde_json::from_str(value).unwrap_or_else(|_| json!(value)));
            }
            _ => match serde_json::from_str(word) {
                Ok(Value::Object(object)) => params.extend(object),
                _ => return Err(format!("{word:?} is neither key=value nor a JSON object")),
            },
        }
    }
    for (key, value) in &mut params {
        match (key.as_str(), value) {
            ("path" | "dir" | "folder" | "destination" | "backup" | "into" | "location", Value::String(path)) => *path = absolute(path)?,
            ("paths", Value::Array(paths)) => {
                for path in paths {
                    if let Value::String(path) = path {
                        *path = absolute(path)?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(params)
}

fn run_command(mut words: Vec<String>) -> Result<String, String> {
    if words.is_empty() || matches!(words.first().map(String::as_str), Some("-h" | "--help")) {
        return Err("name a command: see `lightcraft tools`".into());
    }
    let command = words.remove(0);
    let mut window = Window::connect()?;
    if words.iter().any(|w| w == "-h" || w == "--help") {
        let list = window.call("engine.commands", json!({}))?;
        let found = list.as_array().into_iter().flatten().find(|c| c["id"] == json!(command));
        let found = found.ok_or_else(|| format!("no command {command:?}: see `lightcraft tools`"))?;
        return Ok(format!("{command}  {}\n{}", text(&found["label"]), text(&found["params"])));
    }
    let params = command_params(&words)?;
    window.run(&command, Value::Object(params)).map(|result| pretty(&result))
}

/// The window has a working folder of its own, so a path it gets has to be whole.
fn absolute(path: &str) -> Result<String, String> {
    std::path::absolute(Path::new(path)).map(|p| p.to_string_lossy().into_owned()).map_err(|e| format!("{path:?}: {e}"))
}

/// A JSON string's text, or the value as it is written.
fn text(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_string)
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slider_change_is_a_value_or_a_move_and_anything_else_is_refused() {
        let made = |control: &str, amount: f64, relative: bool| Ok(Change { control: control.into(), amount, relative });
        assert_eq!(change("light.exposure=-0.5"), made("light.exposure", -0.5, false));
        assert_eq!(change("light.exposure+=0.3"), made("light.exposure", 0.3, true));
        assert_eq!(change("light.exposure-=0.3"), made("light.exposure", -0.3, true));
        for bad in ["light.exposure", "=1", "light.exposure=up", "light.exposure=nan"] {
            assert!(change(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_commands_relative_files_are_made_whole_and_other_values_kept() {
        let params = command_params(&["path=a.jpg".into(), r#"{"paths":["b.dng"],"quality":80}"#.into(), "name=a.jpg".into()]).unwrap();
        assert!(Path::new(params["path"].as_str().unwrap()).is_absolute());
        assert!(Path::new(params["paths"][0].as_str().unwrap()).is_absolute());
        assert_eq!(params["quality"], 80);
        assert_eq!(params["name"], "a.jpg");
        assert!(command_params(&["nonsense".into()]).is_err());
    }
}

#[cfg(test)]
mod manifest {
    use std::collections::BTreeSet;

    use super::HELP;

    /// The verbs `clatch.json` lets a person grant: each is its own permission.
    fn declared() -> BTreeSet<String> {
        let manifest: serde_json::Value = serde_json::from_str(include_str!("../../../clapp/clatch.json")).expect("clatch.json parses");
        manifest["connector"]["commands"]
            .as_array()
            .expect("connector.commands")
            .iter()
            .map(|command| command["name"].as_str().expect("a command name").to_owned())
            .collect()
    }

    /// `help` is the agent's only manual: it must describe every declared verb and no other.
    #[test]
    fn help_lists_exactly_the_declared_verbs() {
        // A verb starts its line, two spaces in; further indentation continues the line above.
        let listed: BTreeSet<String> = HELP
            .lines()
            .filter(|line| line.starts_with("  ") && line[2..].starts_with(|c: char| c.is_ascii_lowercase()))
            .filter_map(|line| line.split_whitespace().next())
            .map(str::to_owned)
            .collect();
        assert_eq!(listed, declared());
    }

    /// Every declared verb has a branch in the command runner, so a granted verb is never "unknown command". (Running the
    /// verbs would act on any LightCraft window open on the machine, so the test reads the dispatch instead.)
    #[test]
    fn every_declared_verb_is_dispatched() {
        let source = include_str!("main.rs");
        let dispatch = &source[source.find("fn run(").expect("the command runner")..];
        for verb in declared() {
            assert!(
                dispatch.contains(&format!("\"{verb}\" =>")) || dispatch.contains(&format!("command == \"{verb}\"")),
                "`{verb}` is declared in clatch.json but not dispatched"
            );
        }
    }
}
