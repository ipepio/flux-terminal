/* Review-only wheel input, restricted to the private nested compositor. */
#include <linux/input-event-codes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <wayland-client.h>
#include "wlr-virtual-pointer-unstable-v1-client-protocol.h"

static struct zwlr_virtual_pointer_manager_v1 *manager;
static struct wl_display *display;
static void bind_global(void *data, struct wl_registry *registry, uint32_t name,
                        const char *interface, uint32_t version) {
    (void)data; (void)version;
    if (!strcmp(interface, zwlr_virtual_pointer_manager_v1_interface.name))
        manager = wl_registry_bind(registry, name, &zwlr_virtual_pointer_manager_v1_interface, 1);
}
static void remove_global(void *data, struct wl_registry *registry, uint32_t name) {
    (void)data; (void)registry; (void)name;
}
static const struct wl_registry_listener listener = { bind_global, remove_global };
static uint32_t time_ms(void) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return (uint32_t)(now.tv_sec * 1000ULL + now.tv_nsec / 1000000ULL);
}
static void frame(struct zwlr_virtual_pointer_v1 *ptr) {
    zwlr_virtual_pointer_v1_frame(ptr);
    if (wl_display_roundtrip(display) < 0) exit(3);
    usleep(80000);
}
int main(int argc, char **argv) {
    const char *socket = getenv("WAYLAND_DISPLAY");
    const char *run = getenv("XDG_RUNTIME_DIR");
    if (argc != 6 || !socket || !run || strncmp(run, "/tmp/fx.", 8) ||
        strncmp(socket, run, strlen(run)) || socket[strlen(run)] != '/') return 4;
    unsigned x = strtoul(argv[1], NULL, 10), y = strtoul(argv[2], NULL, 10);
    unsigned width = strtoul(argv[3], NULL, 10), height = strtoul(argv[4], NULL, 10);
    int steps = atoi(argv[5]);
    if (!width || !height || x >= width || y >= height || steps == 0 || steps < -50 || steps > 50) return 5;
    display = wl_display_connect(NULL);
    if (!display) return 6;
    struct wl_registry *registry = wl_display_get_registry(display);
    wl_registry_add_listener(registry, &listener, NULL);
    if (wl_display_roundtrip(display) < 0 || !manager) return 7;
    struct zwlr_virtual_pointer_v1 *ptr = zwlr_virtual_pointer_manager_v1_create_virtual_pointer(manager, NULL);
    zwlr_virtual_pointer_v1_motion_absolute(ptr, time_ms(), x, y, width, height);
    frame(ptr);
    zwlr_virtual_pointer_v1_axis_source(ptr, WL_POINTER_AXIS_SOURCE_WHEEL);
    int direction = steps > 0 ? 1 : -1;
    for (int i = 0; i < (steps > 0 ? steps : -steps); ++i) {
        /* Wayland sign is the inverse of winit's LineDelta. */
        int discrete = -direction;
        wl_fixed_t value = wl_fixed_from_double(15.0 * (double)discrete);
        if (!getenv("FLUX_WHEEL_PIXEL"))
            zwlr_virtual_pointer_v1_axis_discrete(ptr, time_ms(), WL_POINTER_AXIS_VERTICAL_SCROLL, value, discrete);
        zwlr_virtual_pointer_v1_axis(ptr, time_ms(), WL_POINTER_AXIS_VERTICAL_SCROLL, value);
        frame(ptr);
    }
    zwlr_virtual_pointer_v1_destroy(ptr);
    zwlr_virtual_pointer_manager_v1_destroy(manager);
    wl_registry_destroy(registry);
    wl_display_disconnect(display);
    return 0;
}
