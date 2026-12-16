use super::*;
use std::path::Path;

#[test]
fn short_cwd_muestra_ultimo_componente_sin_panico() {
    assert_eq!(short_cwd(Path::new("/home/alguien/proyecto")), "proyecto");
    assert_eq!(short_cwd(Path::new("relativo/dir/")), "dir");
    assert_eq!(short_cwd(Path::new("/")), "/");
}
