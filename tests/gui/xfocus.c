/* Focus a mapped window owned by the fixture process on a private X server. */
#include <X11/Xatom.h>
#include <X11/Xlib.h>
#include <stdlib.h>
#include <string.h>

int main(int argc, char **argv) {
    const char *display = getenv("DISPLAY");
    const char *expected = getenv("FLUX_NESTED_X11");
    if ((argc != 2 && argc != 4) || !display || !expected || strcmp(display, expected)) return 2;
    unsigned long pid = strtoul(argv[1], NULL, 10);
    if (!pid) return 2;
    Display *dpy = XOpenDisplay(display);
    if (!dpy) return 2;
    Window root = DefaultRootWindow(dpy), parent = 0, *children = NULL;
    unsigned int length = 0;
    int result = 1;
    if (XQueryTree(dpy, root, &root, &parent, &children, &length)) {
        Atom pid_atom = XInternAtom(dpy, "_NET_WM_PID", True);
        for (unsigned int i = 0; pid_atom != None && i < length; ++i) {
            Window win = children[i];
            XWindowAttributes attrs;
            if (!XGetWindowAttributes(dpy, win, &attrs) || attrs.map_state != IsViewable) continue;
            Atom type = None;
            int format = 0;
            unsigned long count = 0, more = 0;
            unsigned char *data = NULL;
            int status = XGetWindowProperty(dpy, win, pid_atom, 0, 1, False, XA_CARDINAL,
                                           &type, &format, &count, &more, &data);
            int matches = status == Success && type == XA_CARDINAL && format == 32 &&
                          count == 1 && data && *(unsigned long *)data == pid;
            if (data) XFree(data);
            if (!matches) continue;
            XSetInputFocus(dpy, win, RevertToParent, CurrentTime);
            if (argc == 4) XResizeWindow(dpy, win, atoi(argv[2]), atoi(argv[3]));
            XSync(dpy, False);
            result = 0;
            break;
        }
    }
    if (children) XFree(children);
    XCloseDisplay(dpy);
    return result;
}
