use super::geometry::tabbar_zones;
use super::view::{DOT_SIZE, PAD};
use super::*;
use crate::config::UiConfig;
use crate::painter::Painter;
use crate::panes::PixelRect;
use crate::renderer::CellMetrics;
use crate::theme;
use crate::theme::Theme;
use cosmic_text::{Buffer, Color, FontSystem, SwashCache};
use std::time::{Duration, Instant};

const METRICS: CellMetrics = CellMetrics {
    cell_width: 8.0,
    cell_height: 16.0,
};

#[cfg(target_os = "macos")]
#[test]
fn solo_el_fondo_de_la_barra_mueve_la_ventana() {
    let layout = compute_layout(800, 600, 1.0, &METRICS);
    let x = layout.tabbar.unwrap().x0;
    let hit = |x| layout.top_hit(1, x, 20, true);
    assert_eq!(hit(x + 10), Some(TabHit::Select(0)));
    assert_eq!(hit(x + 195), Some(TabHit::Close(0)));
    assert_eq!(hit(x + 210), Some(TabHit::NewTab));
    assert_eq!(hit(500), Some(TabHit::Background));
    assert_eq!(hit(750), Some(TabHit::CommandPalette));
    assert_eq!(hit(784), Some(TabHit::Settings));
    assert_eq!(layout.top_hit(1, 500, 42, true), None);

    let hidden = compute_layout_with(
        800,
        600,
        1.0,
        &METRICS,
        &UiConfig {
            show_tabbar: false,
            ..UiConfig::default()
        },
    );
    assert_eq!(
        hidden.top_hit(1, x + 10, 20, true),
        Some(TabHit::Background)
    );
    assert_eq!(hidden.top_hit(1, x + 10, 28, true), None);
}

fn status(cwd: &str) -> StatusInfo<'_> {
    StatusInfo {
        cwd,
        git_branch: None,
        sessions: 1,
        panes: 1,
        drawer_open: false,
        zoomed: false,
        osc_exit: None,
        osc_blocks: 0,
        agent_ui: false,
    }
}

struct Canvas {
    pixels: Vec<u32>,
    width: u32,
    height: u32,
}

impl Canvas {
    fn new(width: u32, height: u32) -> Self {
        Self {
            pixels: vec![0; (width * height) as usize],
            width,
            height,
        }
    }

    fn pixel(&self, x: i32, y: i32) -> u32 {
        self.pixels[y as usize * self.width as usize + x as usize]
    }
}

fn painter<'a>(
    canvas: &'a mut Canvas,
    theme: &'a Theme,
    font_system: &'a mut FontSystem,
    swash_cache: &'a mut SwashCache,
    buffer: &'a mut Buffer,
) -> Painter<'a> {
    Painter {
        theme,
        pixels: &mut canvas.pixels,
        width: canvas.width,
        height: canvas.height,
        metrics: &METRICS,
        font_system,
        swash_cache,
        buffer,
    }
}

/// Hueco a la izquierda de la tabbar para los botones de ventana: en macOS el
/// contenido llega bajo la barra de título (fullsize content view).
fn traffic_inset(scale: f64) -> i32 {
    if cfg!(target_os = "macos") {
        (78.0 * scale).round() as i32
    } else {
        0
    }
}

/// Franja superior que ocupa la barra de título integrada de macOS cuando la
/// tabbar está oculta (los botones de ventana siguen ahí).
fn titlebar_band() -> i32 {
    if cfg!(target_os = "macos") { 28 } else { 0 }
}

fn rgb(color: Color) -> u32 {
    u32::from_be_bytes([0, color.r(), color.g(), color.b()])
}

#[test]
fn layout_normal_escalado_y_colapsado() {
    let normal = compute_layout(800, 600, 1.0, &METRICS);
    assert_eq!(
        normal.tabbar,
        Some(PixelRect {
            x0: traffic_inset(1.0),
            y0: 0,
            x1: 800,
            y1: 42
        })
    );
    assert_eq!(normal.crumbbar, None);
    assert_eq!(
        normal.statusbar,
        Some(PixelRect {
            x0: 0,
            y0: 576,
            x1: 800,
            y1: 600
        })
    );
    assert_eq!(
        normal.workspace,
        PixelRect {
            x0: 0,
            y0: 42,
            x1: 800,
            y1: 576
        }
    );
    assert_eq!(normal.pane_header_h, 28);
    let scaled = compute_layout(1600, 1200, 2.0, &METRICS);
    assert_eq!(scaled.tabbar.unwrap().y1, 84);
    assert_eq!(scaled.crumbbar, None);
    assert_eq!(scaled.workspace.y0, 84);
    assert_eq!(scaled.statusbar.unwrap().y0, 1152);
    assert_eq!(scaled.pane_header_h, 56);
    // 42 + 24 + 4 filas de 16 px = 130.
    assert!(compute_layout(800, 130, 1.0, &METRICS).tabbar.is_some());
    for (width, height) in [(800, 129), (0, 600), (800, 0)] {
        let collapsed = compute_layout(width, height, 1.0, &METRICS);
        assert_eq!(collapsed.tabbar, None);
        assert_eq!(collapsed.crumbbar, None);
        assert_eq!(collapsed.statusbar, None);
        assert_eq!(collapsed.pane_header_h, 0);
        assert_eq!(
            collapsed.workspace,
            PixelRect {
                x0: 0,
                y0: 0,
                x1: width as i32,
                y1: height as i32
            }
        );
    }
}

#[test]
fn configured_chrome_bands_are_independent() {
    let full = UiConfig::default();
    let no_topbar = compute_layout_with(
        800,
        480,
        1.0,
        &METRICS,
        &UiConfig {
            show_topbar: false,
            ..full
        },
    );
    assert_eq!(no_topbar, compute_layout(800, 480, 1.0, &METRICS));
    assert_eq!(
        no_topbar.tabbar,
        Some(PixelRect {
            x0: traffic_inset(1.0),
            y0: 0,
            x1: 800,
            y1: 42
        })
    );
    assert_eq!(no_topbar.crumbbar, None);
    assert_eq!(no_topbar.workspace.y0, 42);
    let expanded = compute_layout_with(
        800,
        480,
        1.0,
        &METRICS,
        &UiConfig {
            compact: false,
            ..full
        },
    );
    assert_eq!(expanded.crumbbar.unwrap().y0, 42);
    assert_eq!(expanded.workspace.y0, 70);
    assert_eq!(
        no_topbar.statusbar,
        compute_layout(800, 480, 1.0, &METRICS).statusbar
    );

    let no_tabbar = compute_layout_with(
        800,
        480,
        1.0,
        &METRICS,
        &UiConfig {
            show_tabbar: false,
            ..full
        },
    );
    assert_eq!(no_tabbar.tabbar, None);
    assert_eq!(no_tabbar.crumbbar, None);
    // Sin tabbar, macOS conserva la franja de los botones de ventana.
    assert_eq!(
        no_tabbar.titlebar,
        (titlebar_band() > 0).then_some(PixelRect {
            x0: 0,
            y0: 0,
            x1: 800,
            y1: titlebar_band()
        })
    );
    assert_eq!(no_tabbar.workspace.y0, titlebar_band());

    let no_crumbbar = compute_layout_with(
        800,
        480,
        1.0,
        &METRICS,
        &UiConfig {
            show_crumbbar: false,
            ..full
        },
    );
    assert_eq!(no_crumbbar.crumbbar, None);
    assert_eq!(no_crumbbar.workspace.y0, 42);

    let no_statusbar = compute_layout_with(
        800,
        480,
        1.0,
        &METRICS,
        &UiConfig {
            show_statusbar: false,
            ..full
        },
    );
    assert_eq!(no_statusbar.statusbar, None);
    assert_eq!(no_statusbar.crumbbar.unwrap().y1, 70);
    assert_eq!(no_statusbar.workspace.y1, 480);

    let no_headers = compute_layout_with(
        800,
        480,
        1.0,
        &METRICS,
        &UiConfig {
            show_pane_headers: false,
            ..full
        },
    );
    assert_eq!(no_headers.pane_header_h, 0);

    let no_bars = compute_layout_with(
        800,
        480,
        1.0,
        &METRICS,
        &UiConfig {
            show_topbar: false,
            show_tabbar: false,
            show_crumbbar: false,
            show_statusbar: false,
            ..full
        },
    );
    assert_eq!(
        no_bars.workspace,
        PixelRect {
            x0: 0,
            // macOS mantiene la franja de botones aunque no haya bandas.
            y0: titlebar_band(),
            x1: 800,
            y1: 480
        }
    );
    assert_eq!(no_bars.pane_header_h, 28);
}

#[test]
fn tabs_comparten_limites_de_pintado_y_hit_test() {
    let bar = PixelRect {
        x0: 0,
        y0: 0,
        x1: 800,
        y1: 42,
    };
    let tabbar_hit = |bar, count, x, y| tabbar_hit(bar, count, x, y, true);
    // Área de tabs 736: slot = (736 - 28) / 3 = 236 → tope 200.
    for idx in 0..3 {
        let rect = tab_rect(bar, idx, 3).unwrap();
        assert_eq!(rect.x0, idx as i32 * 200);
        assert_eq!(rect.x1, idx as i32 * 200 + 200);
        assert_eq!((rect.y0, rect.y1), (0, 42));
        assert_eq!(
            tabbar_hit(bar, 3, rect.x0, rect.y0),
            Some(TabHit::Select(idx))
        );
    }
    assert_eq!(tab_rect(bar, 3, 3), None);
    // Tiras contiguas a toda la altura: no hay huecos ni insets muertos.
    assert_eq!(tab_rect(bar, 0, 1).unwrap().x1, 200);
    assert_eq!(tabbar_hit(bar, 3, 100, 0), Some(TabHit::Select(0)));
    assert_eq!(tabbar_hit(bar, 3, 100, 41), Some(TabHit::Select(0)));
    assert_eq!(tabbar_hit(bar, 3, 200, 21), Some(TabHit::Select(1)));
    assert_eq!(tabbar_hit(bar, 3, 400, 21), Some(TabHit::Select(2)));
    assert_eq!(tabbar_hit(bar, 3, 100, 42), None);
    // Zona × de la pestaña 2: [578, 600).
    assert_eq!(tabbar_hit(bar, 3, 577, 21), Some(TabHit::Select(2)));
    assert_eq!(tabbar_hit(bar, 3, 578, 21), Some(TabHit::Close(2)));
    assert_eq!(tabbar_hit(bar, 3, 599, 21), Some(TabHit::Close(2)));
    // × de la pestaña 0 y de la del medio.
    assert_eq!(tabbar_hit(bar, 3, 177, 21), Some(TabHit::Select(0)));
    assert_eq!(tabbar_hit(bar, 3, 178, 21), Some(TabHit::Close(0)));
    assert_eq!(tabbar_hit(bar, 3, 377, 21), Some(TabHit::Select(1)));
    assert_eq!(tabbar_hit(bar, 3, 378, 21), Some(TabHit::Close(1)));
    assert_eq!(tabbar_hit(bar, 3, 399, 21), Some(TabHit::Close(1)));
    // `+` tras la última pestaña: área 28×42 en [600, 628) × [0, 42).
    assert_eq!(tabbar_hit(bar, 3, 600, 21), Some(TabHit::NewTab));
    assert_eq!(tabbar_hit(bar, 3, 627, 21), Some(TabHit::NewTab));
    assert_eq!(tabbar_hit(bar, 3, 628, 21), None);
    assert_eq!(tabbar_hit(bar, 3, 610, 0), Some(TabHit::NewTab));
    assert_eq!(tabbar_hit(bar, 3, 610, 41), Some(TabHit::NewTab));
    assert_eq!(tabbar_hit(bar, 3, 610, 42), None);
    // Lupa y engranaje: botones 28×28 centrados en sus áreas de 32 px.
    assert_eq!(tabbar_hit(bar, 3, 737, 21), None);
    assert_eq!(tabbar_hit(bar, 3, 738, 21), Some(TabHit::CommandPalette));
    assert_eq!(tabbar_hit(bar, 3, 765, 21), Some(TabHit::CommandPalette));
    assert_eq!(tabbar_hit(bar, 3, 766, 21), None);
    assert_eq!(tabbar_hit(bar, 3, 769, 21), None);
    assert_eq!(tabbar_hit(bar, 3, 770, 21), Some(TabHit::Settings));
    assert_eq!(tabbar_hit(bar, 3, 797, 21), Some(TabHit::Settings));
    assert_eq!(tabbar_hit(bar, 3, 798, 21), None);
    // Fuera de la banda.
    assert_eq!(tabbar_hit(bar, 3, 10, 42), None);
    assert_eq!(tabbar_hit(bar, 3, -1, 21), None);
    // Sin pestañas: `+` en el borde izquierdo a toda la altura y herramientas.
    assert_eq!(tabbar_hit(bar, 0, 10, 0), Some(TabHit::NewTab));
    assert_eq!(tabbar_hit(bar, 0, 10, 41), Some(TabHit::NewTab));
    assert_eq!(tabbar_hit(bar, 0, 60, 21), None);
    assert_eq!(tabbar_hit(bar, 0, 740, 21), Some(TabHit::CommandPalette));
    // Demasiado estrecha para las herramientas.
    let narrow = PixelRect {
        x0: 0,
        y0: 0,
        x1: 80,
        y1: 42,
    };
    assert_eq!(tabbar_hit(narrow, 1, 10, 21), Some(TabHit::Select(0)));
    assert_eq!(tabbar_hit(narrow, 1, 70, 21), Some(TabHit::NewTab));
    assert_eq!(tabbar_hit(narrow, 2, 10, 21), Some(TabHit::Select(0)));
    assert_eq!(tabbar_hit(narrow, 2, 25, 21), Some(TabHit::Select(0)));
    assert_eq!(tabbar_hit(narrow, 2, 26, 21), Some(TabHit::Select(1)));
    // Pestaña estrecha (26 px < MIN_CLOSE_SLOT): nunca hay Close.
    assert_eq!(tabbar_hit(narrow, 2, 19, 21), Some(TabHit::Select(0)));
    assert_eq!(tabbar_hit(narrow, 2, 40, 21), Some(TabHit::Select(1)));
    assert_eq!(tabbar_hit(narrow, 2, 51, 21), Some(TabHit::Select(1)));
    assert_eq!(tabbar_hit(narrow, 2, 52, 21), Some(TabHit::NewTab));
}

#[test]
fn herramientas_ocultas_no_capturan_clics_y_el_cajon_esta_abajo() {
    let layout = compute_layout(800, 600, 1.0, &METRICS);
    // Zonas de la barra sin el hueco de botones: el test mide anchos de slot.
    let bar = PixelRect {
        x0: 0,
        ..layout.tabbar.unwrap()
    };
    assert_eq!(tabbar_hit(bar, 1, 750, 21, false), None);
    assert_eq!(tabbar_hit(bar, 1, 780, 21, false), None);
    // Sin herramientas el área de tabs es 800: slot (800-28)/4 = 193.
    assert_eq!(tabbar_hit(bar, 4, 750, 21, false), Some(TabHit::Close(3)));
    // Con herramientas el área es 736: slot (736-28)/4 = 177; + en 708..736.
    assert_eq!(tabbar_hit(bar, 4, 733, 21, true), Some(TabHit::NewTab));
    assert_eq!(tabbar_hit(bar, 4, 735, 21, true), Some(TabHit::NewTab));
    assert!(tabbar_hit(bar, 4, 736, 21, true).is_none());
    let [palette, settings] = tabbar_zones(bar, true).1.unwrap();
    for button in [palette, settings] {
        assert_eq!((button.x1 - button.x0, button.y1 - button.y0), (28, 28));
    }
    let drawer = drawer_button(layout.statusbar.unwrap()).unwrap();
    assert!(drawer.contains(768, 576));
    assert!(drawer.contains(799, 599));
    assert!(!drawer.contains(767, 599));
    assert!(!drawer.contains(780, 21));
}

#[test]
fn pane_header_hit_cubre_los_tres_botones() {
    let rect = PixelRect {
        x0: 0,
        y0: 0,
        x1: 300,
        y1: 28,
    };
    assert_eq!(
        pane_header_hit(rect, 222, 14),
        Some(PaneHeaderHit::SplitRight)
    );
    assert_eq!(
        pane_header_hit(rect, 247, 14),
        Some(PaneHeaderHit::SplitRight)
    );
    assert_eq!(
        pane_header_hit(rect, 248, 14),
        Some(PaneHeaderHit::SplitDown)
    );
    assert_eq!(
        pane_header_hit(rect, 273, 14),
        Some(PaneHeaderHit::SplitDown)
    );
    assert_eq!(
        pane_header_hit(rect, 274, 14),
        Some(PaneHeaderHit::ClosePane)
    );
    assert_eq!(
        pane_header_hit(rect, 299, 14),
        Some(PaneHeaderHit::ClosePane)
    );
    assert_eq!(pane_header_hit(rect, 221, 14), None);
    assert_eq!(pane_header_hit(rect, 10, 14), None);
    assert_eq!(pane_header_hit(rect, 300, 14), None);
    assert_eq!(pane_header_hit(rect, 10, 28), None);
    let narrow = PixelRect {
        x0: 0,
        y0: 0,
        x1: 60,
        y1: 28,
    };
    assert_eq!(pane_header_hit(narrow, 30, 14), None);
}

#[test]
fn toast_saneado_acotado_y_expiracion() {
    let toast = Toast::new("hola\u{7}\n mundo");
    assert!(!toast.message.contains('\u{7}'));
    assert!(!toast.message.contains('\n'));
    assert_eq!(toast.message, "hola mundo");
    let long = Toast::new(&"a".repeat(500));
    assert_eq!(long.message.chars().count(), TOAST_MAX_CHARS);
    let now = Instant::now();
    assert!(toast.active(now));
    assert!(toast.active(toast.expires_at - Duration::from_millis(1)));
    assert!(!toast.active(toast.expires_at));
    assert!(!toast.active(toast.expires_at + Duration::from_secs(1)));
}

#[test]
fn toast_rect_centrado_sobre_la_statusbar() {
    let rect = toast_rect(800, 600, 576, 100).unwrap();
    assert_eq!(rect.x0, 336);
    assert_eq!(rect.x1, 464);
    assert_eq!(rect.y0, 536);
    assert_eq!(rect.y1, 566);
    // Sin statusbar ancla al fondo del workspace.
    let rect = toast_rect(800, 480, 480, 4).unwrap();
    assert_eq!(rect.y1, 470);
    // Ventana demasiado estrecha o sin espacio vertical.
    assert!(toast_rect(40, 600, 576, 100).is_none());
    assert!(toast_rect(800, 30, 20, 100).is_none());
    assert!(toast_rect(0, 600, 576, 100).is_none());
}

#[test]
fn toast_pinta_pill_borde_y_texto() {
    let (width, height) = (640, 400);
    let rect = toast_rect(width as i32, height as i32, 376, 80).unwrap();
    let mut canvas = Canvas::new(width, height);
    let default_theme = theme::Theme::default();
    let mut font_system = FontSystem::new();
    let mut swash_cache = SwashCache::new();
    let mut buffer = Buffer::new(&mut font_system, cosmic_text::Metrics::new(14.0, 16.0));
    {
        let mut painter = painter(
            &mut canvas,
            &default_theme,
            &mut font_system,
            &mut swash_cache,
            &mut buffer,
        );
        render_toast(&mut painter, rect, "Configuración recargada");
    }
    let mid_y = (rect.y0 + rect.y1) / 2;
    let mid_x = (rect.x0 + rect.x1) / 2;
    assert_eq!(canvas.pixel(mid_x, rect.y0 + 2), rgb(default_theme.surface));
    assert_eq!(
        canvas.pixel(rect.x0, mid_y),
        rgb(default_theme.focus_border)
    );
    assert_eq!(
        canvas.pixel(rect.x1 - 1, mid_y),
        rgb(default_theme.focus_border)
    );
    // Esquina redondeada: el relleno no llega al borde extremo.
    assert_eq!(canvas.pixel(rect.x0, rect.y0), 0);
    // Texto brillante pintado y recortado a la píldora.
    assert!(
        canvas
            .pixels
            .iter()
            .any(|&value| value == rgb(default_theme.bright))
    );
    let mut canvas2 = Canvas::new(width, height);
    let mut font_system2 = FontSystem::new();
    let mut swash_cache2 = SwashCache::new();
    let mut buffer2 = Buffer::new(&mut font_system2, cosmic_text::Metrics::new(14.0, 16.0));
    let wide = toast_rect(width as i32, height as i32, 376, 5000).unwrap();
    {
        let mut painter = painter(
            &mut canvas2,
            &default_theme,
            &mut font_system2,
            &mut swash_cache2,
            &mut buffer2,
        );
        render_toast(&mut painter, wide, &"x".repeat(500));
    }
    assert_eq!(canvas2.pixel(wide.x1 + 2, (wide.y0 + wide.y1) / 2), 0);
}

#[test]
fn chrome_pinta_acentos_puntos_y_herramientas() {
    let (width, height) = (640, 200);
    let layout = compute_layout(width, height, 1.0, &METRICS);
    let mut ws = flux_workspace::Workspace::new();
    let id = ws.create_tab("/tmp".into()).unwrap();
    let id2 = ws.create_tab("/tmp".into()).unwrap();
    let tabs = [
        TabItem {
            id,
            label: "uno",
            active: true,
        },
        TabItem {
            id: id2,
            label: "dos",
            active: false,
        },
    ];
    let mut canvas = Canvas::new(width, height);
    let default_theme = theme::Theme::default();
    let mut font_system = FontSystem::new();
    let mut swash_cache = SwashCache::new();
    let mut buffer = Buffer::new(&mut font_system, cosmic_text::Metrics::new(14.0, 16.0));
    let mut info = status("/home/dev/proj");
    info.git_branch = Some("fixture");
    info.zoomed = true;
    info.agent_ui = true;
    {
        let mut painter = painter(
            &mut canvas,
            &default_theme,
            &mut font_system,
            &mut swash_cache,
            &mut buffer,
        );
        render_tabbar(&mut painter, layout.tabbar.unwrap(), &tabs, true);
        render_pane_header(
            &mut painter,
            PixelRect {
                y1: layout.workspace.y0 + layout.pane_header_h,
                ..layout.workspace
            },
            true,
            "fixture\n\u{202e}",
            Some(1),
        );
        render_statusbar(
            &mut painter,
            layout.statusbar.unwrap(),
            &info,
            &UiConfig::default(),
        );
    }
    // Pestaña activa: relleno bg a toda la altura y acento superior de 2 px;
    // la inactiva no pinta relleno. La tira es contigua y conserva separador.
    // Las x se desplazan por el hueco de botones de ventana (macOS).
    let bx = layout.tabbar.unwrap().x0;
    // Linux: línea de acento en el borde superior de la pestaña.
    #[cfg(not(target_os = "macos"))]
    {
        assert_eq!(canvas.pixel(bx + 10, 0), rgb(theme::TAB_ACCENT));
        assert_eq!(canvas.pixel(bx + 10, 1), rgb(theme::TAB_ACCENT));
    }
    // macOS: cápsula separada del canto y de los extremos (la chrome llega al
    // borde de la ventana).
    #[cfg(target_os = "macos")]
    {
        // Indicador corto, centrado y atenuado: no toca el canto ni los
        // extremos de la pestaña.
        let accent = crate::painter::blend(theme::TAB_ACCENT, theme::BG, 0.55);
        assert_eq!(canvas.pixel(bx + 100, 0), rgb(theme::BG));
        assert_eq!(canvas.pixel(bx + 100, 7), rgb(accent));
        assert_eq!(canvas.pixel(bx + 2, 7), rgb(theme::BG));
        assert_eq!(canvas.pixel(bx + 197, 7), rgb(theme::BG));
        assert_eq!(canvas.pixel(bx + 40, 7), rgb(theme::BG));
    }
    assert_eq!(canvas.pixel(bx, 4), rgb(theme::BG));
    assert_eq!(canvas.pixel(bx + 100, 2), rgb(theme::BG));
    assert_eq!(canvas.pixel(bx + 100, 20), rgb(theme::BG));
    assert_eq!(canvas.pixel(bx + 100, 40), rgb(theme::BG));
    assert_eq!(canvas.pixel(bx + 300, 4), rgb(theme::CHROME_BG));
    assert_eq!(canvas.pixel(bx + 300, 20), rgb(theme::CHROME_BG));
    assert_eq!(canvas.pixel(bx + 199, 20), rgb(theme::LINE));
    assert_eq!(canvas.pixel(bx + 399, 20), rgb(theme::LINE));
    assert_eq!(canvas.pixel(1, 41), rgb(theme::LINE));
    // `+` no es botón redondeado: fondo de barra en su área.
    assert_eq!(canvas.pixel(bx + 403, 20), rgb(theme::CHROME_BG));
    // Cabecera de panel enfocada: punto de acento.
    let dot_y = layout.workspace.y0 + (layout.pane_header_h - DOT_SIZE) / 2;
    assert_eq!(canvas.pixel(PAD, dot_y), rgb(theme::ACCENT));
    assert_eq!(canvas.pixel(PAD + 5, dot_y + 5), rgb(theme::ACCENT));
    // La rama Git ahora está en la barra inferior, no sobre el panel.
    assert!(
        canvas
            .pixels
            .iter()
            .skip(176 * 640)
            .take(24 * 640)
            .any(|&value| value == rgb(default_theme.magenta))
    );
    assert_eq!(canvas.pixel(300, 52), rgb(default_theme.header_focused_bg));
    assert_eq!(
        canvas.pixel(300, layout.workspace.y0 + layout.pane_header_h - 1),
        rgb(theme::LINE)
    );
    let [palette, settings] = tabbar_zones(layout.tabbar.unwrap(), true).1.unwrap();
    for button in [
        palette,
        settings,
        drawer_button(layout.statusbar.unwrap()).unwrap(),
    ] {
        assert!((button.y0..button.y1).any(|y| {
            (button.x0..button.x1).any(|x| canvas.pixel(x, y) == rgb(default_theme.dim))
        }));
    }
}
