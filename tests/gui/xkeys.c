/* Test input exclusively on an Xwayland display supplied by gui-smoke.sh. */
#include <X11/Xlib.h>
#include <X11/XKBlib.h>
#include <X11/keysym.h>
#include <X11/extensions/XTest.h>
#include <locale.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <wchar.h>

static Display *d;
static unsigned delay = 15;
static int spare;

static void emit(KeyCode code, Bool press) {
    if (!code || !XTestFakeKeyEvent(d, code, press, CurrentTime)) exit(2);
    XSync(d, False);
    usleep(delay * 1000);
}

static void key(KeySym sym) {
    if (!sym) exit(3);
    KeyCode code = XKeysymToKeycode(d, sym);
    if (code && XkbKeycodeToKeysym(d, code, 0, 0) != sym &&
        XkbKeycodeToKeysym(d, code, 0, 1) == sym) {
        XkbStateRec state;
        if (XkbGetState(d, XkbUseCoreKbd, &state) != Success) exit(9);
        KeyCode shift = (state.mods & ShiftMask) ? 0 : XKeysymToKeycode(d, XK_Shift_L);
        if (shift) emit(shift, True);
        emit(code, True);
        emit(code, False);
        if (shift) emit(shift, False);
        return;
    }
    if (!code || XkbKeycodeToKeysym(d, code, 0, 0) != sym) {
        code = spare--;
        XChangeKeyboardMapping(d, code, 1, &sym, 1);
        XSync(d, False);
        usleep(100000);
    }
    emit(code, True);
    emit(code, False);
}

int main(int argc, char **argv) {
    int low;
    if (!getenv("FLUX_NESTED_X11") || strcmp(getenv("FLUX_NESTED_X11"), getenv("DISPLAY") ?: "")) return 4;
    if (!setlocale(LC_CTYPE, "") || !(d = XOpenDisplay(NULL))) return 5;
    XDisplayKeycodes(d, &low, &spare);
    for (int i = 1; i < argc; ++i) {
        const char *a = argv[i];
        if (*a == '-') {
            if (i + 1 == argc) return 6;
            const char *v = argv[++i];
            if (!strcmp(a, "-d")) delay = atoi(v);
            else if (!strcmp(a, "-s")) usleep(atoi(v) * 1000);
            else if (!strcmp(a, "-k")) key(XStringToKeysym(v));
            else if ((!strcmp(v, "ctrl") || !strcmp(v, "shift")) && (!strcmp(a, "-M") || !strcmp(a, "-m")))
                emit(XKeysymToKeycode(d, !strcmp(v, "ctrl") ? XK_Control_L : XK_Shift_L), a[1] == 'M');
            else return 7;
        } else {
            mbstate_t state = {0};
            while (*a) {
                wchar_t c;
                size_t n = mbrtowc(&c, a, strlen(a), &state);
                if (n == (size_t)-1 || n == (size_t)-2 || !n) return 8;
                if (c < 0) return 8;
                key(c <= 0xff ? (unsigned)c : (0x01000000u | (unsigned)c));
                a += n;
            }
        }
    }
    XCloseDisplay(d);
    return 0;
}
