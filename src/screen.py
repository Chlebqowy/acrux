"""One local, explicitly approved X11 operation per invocation."""
import ctypes as c
import os
import subprocess as sp
import sys
import tempfile
import time

USAGE = "acrux-ai --screen window|desktop shot | click X Y | scroll X Y up|down | type TEXT"


def parse(args):
    match args:
        case ["window", "type", value] if (0 < len(value) <= 80 and value.isascii()
                                          and value.isprintable() and value.strip()):
            return
        case ["window" | "desktop", "shot"]:
            return
        case ["window" | "desktop", "click", x, y] | ["window" | "desktop", "scroll", x, y, "up" | "down"]:
            if all(v.isascii() and v.isdecimal() and len(v) <= 5 for v in (x, y)):
                return
    raise ValueError(USAGE)


def mouse(*args):
    return sp.check_output(["/usr/bin/xdotool", *args], timeout=3, text=True).strip()


def bounds(target):
    if target == "root":
        return 0, 0, *map(int, mouse("getdisplaygeometry").split())
    fields = dict(line.split("=", 1) for line in
                  mouse("getwindowgeometry", "--shell", target).splitlines())
    return tuple(int(fields[k]) for k in ("X", "Y", "WIDTH", "HEIGHT"))


def snapshot(target, w, h):
    with tempfile.NamedTemporaryFile(suffix=".jpg", delete=False) as out:
        try:
            sp.run(["/usr/bin/import", "-silent", "-window", target, "-resize",
                    "1024x768>", "-strip", "-quality", "70", "jpeg:-"],
                   stdout=out, check=True, timeout=6)
        except BaseException:
            os.unlink(out.name)
            raise
    print(f"{w}x{h} original pixels {out.name}")


def require_local():
    # logind resolves "self" from the process, independent of XDG_SESSION_ID.
    if any(os.getenv(k) for k in ("SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY")):
        raise ValueError("Screen control is local only")
    props = ("User", "Type", "Display", "Active", "Remote", "LockedHint")
    result = sp.check_output(
        ["/usr/bin/loginctl", "show-session", "self", *[f"--property={p}" for p in props]],
        text=True, timeout=3, env={"PATH": "/usr/bin"})
    session = dict(line.split("=", 1) for line in result.splitlines())
    display = session.get("Display", "")
    if (not display.startswith(":") or os.getenv("DISPLAY") not in (display, display + ".0")
            or session.get("User") != str(os.getuid()) or session.get("Type") != "x11"
            or session.get("Remote") != "no" or session.get("Active") != "yes"
            or session.get("LockedHint") != "no"):
        raise ValueError("Requires an active unlocked local X11 login on this display")


def run(args):
    parse(args)
    require_local()
    scope, action, *values = args
    target = "root" if scope == "desktop" else mouse("getactivewindow")
    geometry = bounds(target)
    left, top, w, h = geometry
    if action in ("click", "scroll"):
        x, y = map(int, values[:2])
        if x >= w or y >= h:
            raise ValueError("Outside target")
    name = "Entire desktop" if target == "root" else ascii(mouse("getwindowname", target)[:90])
    warning = (f"Target {name} ({target}, {w}×{h})\nRequested {action} {values!r}\n\n"
               "Screenshots may share private data with the model. Input can send messages, "
               "delete files or affect the wrong app. Reject unexpected requests.\n\n"
               "After approval hold Esc during the one-second delay to stop.")
    sp.run(["/usr/bin/zenity", "--question", "--title=Acrux screen control",
            "--default-cancel", "--no-markup", "--timeout=30", "--width=440",
            "--ok-label=Allow once", "--cancel-label=Deny", "--text=" + warning], check=True)

    # Read only the Escape bit during the short cancellation interval.
    lib = c.CDLL("libX11.so.6")
    lib.XOpenDisplay.restype = c.c_void_p
    display = c.c_void_p(lib.XOpenDisplay(None))
    if not display:
        raise ValueError("Display unavailable")
    code = lib.XKeysymToKeycode(display, 0xff1b)
    keys = c.create_string_buffer(32)
    for _ in range(40):
        lib.XQueryKeymap(display, keys)
        if not code or keys.raw[code // 8] & (1 << (code % 8)):
            raise ValueError("Cancelled")
        time.sleep(.025)
    require_local()
    if bounds(target) != geometry or (target != "root" and mouse("getactivewindow") != target):
        raise ValueError("Target changed")
    if action == "shot":
        snapshot(target, w, h)
    elif action == "type":
        mouse("type", "--delay", "2", "--", values[0])
    else:
        mouse("mousemove", str(left + x), str(top + y))
        pos = dict(line.split("=") for line in mouse("getmouselocation", "--shell").splitlines())
        if (int(pos["X"]), int(pos["Y"])) != (left + x, top + y):
            raise ValueError("Pointer outside display")
        if target != "root" and (pos["WINDOW"] != target or mouse("getactivewindow") != target):
            raise ValueError("Pointer outside focused window")
        mouse("click", "1" if action == "click" else "4" if values[-1] == "up" else "5")


if __name__ == "__main__":
    try:
        # Anonymous per-user abstract socket prevents overlapping requests.
        import socket
        lock = socket.socket(socket.AF_UNIX)
        try:
            lock.bind(f"\0acrux-screen-{os.getuid()}")
        except OSError:
            sys.exit("Screen control unavailable. Stop remote sharing or another screen request first.")
        run(sys.argv[1:])
    except (ValueError, OSError) as exc:
        sys.exit(str(exc))
    except sp.SubprocessError:
        sys.exit("Screen request denied, expired or failed")
