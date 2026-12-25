mod audio;
#[cfg_attr(target_os="ios", path="ios_movies.rs")]
mod movie_stream;
mod bindings;
mod fonts;
mod render;
mod settings;
mod updates;
mod ui;
mod title_lettering;
mod window_size;
mod runtime;
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod touch;

#[cfg(target_os = "ios")]
mod ios_resources;
