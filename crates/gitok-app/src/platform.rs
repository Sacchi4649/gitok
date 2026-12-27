//! Yang berbeda di setiap sistem operasi: satu modul kecil untuk setiap
//! kemampuan. Selebihnya, aplikasi tidak perlu tahu sedang berjalan di mana.

pub(crate) mod console;
pub(crate) mod folders;
pub(crate) mod programs;
pub(crate) mod shortcuts;
pub(crate) mod termination;
pub(crate) mod trash;
pub(crate) mod window;
