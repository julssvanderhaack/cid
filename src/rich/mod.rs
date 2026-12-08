//! El editor de las notas, con formato (al estilo de OneNote).

pub mod html;
pub mod model;
pub mod view;

pub use view::{Cmd, NoteView};
