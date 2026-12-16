local scale = os.getenv("FLUX_GUI_SCALE") == "2" and 2 or 1
hl.monitor({ output = "", mode = "preferred", position = "auto", scale = scale })
hl.config({
    animations = { enabled = false },
    misc = { disable_hyprland_logo = true, disable_splash_rendering = true },
    debug = { disable_logs = false },
    ecosystem = { no_update_news = true, no_donation_nag = true, enforce_permissions = false },
})
