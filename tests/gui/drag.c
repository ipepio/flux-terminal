/* Review-only mouse input, restricted to the private nested compositor. */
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
    usleep(100000);
}

int main(int argc, char **argv) {
    const char *socket = getenv("WAYLAND_DISPLAY");
    const char *run = getenv("XDG_RUNTIME_DIR");
    if ((argc != 7 && argc != 8) || !socket || !run || strncmp(run, "/tmp/fx.", 8) ||
        strncmp(socket, run, strlen(run)) || socket[strlen(run)] != '/') return 4;
    unsigned button = BTN_LEFT;
    if (argc == 8) {
        if (!strcmp(argv[7], "right")) button = BTN_RIGHT;
        else if (!strcmp(argv[7], "middle")) button = BTN_MIDDLE;
        else if (strcmp(argv[7], "left")) return 5;
    }
    unsigned x, y, x1, y1, width, height;
    x = strtoul(argv[1], NULL, 10); y = strtoul(argv[2], NULL, 10);
    x1 = strtoul(argv[3], NULL, 10); y1 = strtoul(argv[4], NULL, 10);
    width = strtoul(argv[5], NULL, 10); height = strtoul(argv[6], NULL, 10);
    if (!width || !height || x >= width || x1 >= width || y >= height || y1 >= height) return 5;
    display = wl_display_connect(NULL);
    if (!display) return 6;
    struct wl_registry *registry = wl_display_get_registry(display);
    wl_registry_add_listener(registry, &listener, NULL);
    if (wl_display_roundtrip(display) < 0 || !manager) return 7;
    struct zwlr_virtual_pointer_v1 *ptr = zwlr_virtual_pointer_manager_v1_create_virtual_pointer(manager, NULL);
    zwlr_virtual_pointer_v1_motion_absolute(ptr, time_ms(), x, y, width, height);
    frame(ptr);
    zwlr_virtual_pointer_v1_button(ptr, time_ms(), button, WL_POINTER_BUTTON_STATE_PRESSED);
    frame(ptr);
    zwlr_virtual_pointer_v1_motion_absolute(ptr, time_ms(), x1, y1, width, height);
    frame(ptr);
    zwlr_virtual_pointer_v1_button(ptr, time_ms(), button, WL_POINTER_BUTTON_STATE_RELEASED);
    frame(ptr);
    zwlr_virtual_pointer_v1_destroy(ptr);
    zwlr_virtual_pointer_manager_v1_destroy(manager);
    wl_registry_destroy(registry);
    wl_display_disconnect(display);
    return 0;
}
