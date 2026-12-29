"""Probe only a temporary copy of LabTwin, on a never-activated Win32 desktop.

Usage: python tests/window_probe.py [path/to/LabTwin.exe]
Requires Windows 10/11, WebView2 and Pillow. No global input, screen captures,
or desktop switching. A desktop creation failure stops the test.
"""
import argparse
from contextlib import contextmanager
import ctypes as c
from ctypes import wintypes as wt
import json
import os
from pathlib import Path
import shutil
import tempfile
import time
import uuid
from concurrent.futures import ThreadPoolExecutor

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
U = c.WinDLL("user32", use_last_error=True)
K = c.WinDLL("kernel32", use_last_error=True)
G = c.WinDLL("gdi32", use_last_error=True)
DWM = c.WinDLL("dwmapi", use_last_error=True)
H, P, U32, B, I = wt.HANDLE, c.c_void_p, wt.DWORD, wt.BOOL, c.c_int
W, S = wt.LPWSTR, wt.LPCWSTR
PTR, LONG_PTR = c.c_size_t, c.c_ssize_t
CB = c.WINFUNCTYPE(B, H, LONG_PTR)


class StartInfo(c.Structure):
    _fields_ = [
        ("cb", U32), ("reserved", W), ("desktop", W), ("title", W),
        ("geometry_flags", U32 * 8), ("show", wt.WORD), ("reserved2", wt.WORD),
        ("reserved3", P), ("stdin", H), ("stdout", H), ("stderr", H),
    ]


class ProcessInfo(c.Structure):
    _fields_ = [("process", H), ("thread", H), ("pid", U32), ("tid", U32)]


class BitmapInfo(c.Structure):
    _fields_ = [
        ("size", U32), ("width", I), ("height", I), ("planes", wt.WORD),
        ("bits", wt.WORD), ("rest", U32 * 6),
    ]


def bind(dll, name, result, *args):
    f = getattr(dll, name)
    f.argtypes, f.restype = args, result
    return f


create_desk = bind(U, "CreateDesktopW", H, S, S, P, U32, U32, P)
set_desk = bind(U, "SetThreadDesktop", B, H)
close_desk = bind(U, "CloseDesktop", B, H)
enum_windows = bind(U, "EnumDesktopWindows", B, H, CB, LONG_PTR)
get_pid = bind(U, "GetWindowThreadProcessId", U32, H, P)
window_text = bind(U, "GetWindowTextW", I, H, W, I)
class_name = bind(U, "GetClassNameW", I, H, W, I)
find_child = bind(U, "FindWindowExW", H, H, H, S, S)
at_point = bind(U, "ChildWindowFromPointEx", H, H, wt.POINT, U32)
style = bind(U, "GetWindowLongPtrW", LONG_PTR, H, I)
visible = bind(U, "IsWindowVisible", B, H)
maximized = bind(U, "IsZoomed", B, H)
minimized = bind(U, "IsIconic", B, H)
window_rect = bind(U, "GetWindowRect", B, H, P)
get_client = bind(U, "GetClientRect", B, H, P)
screen_point = bind(U, "ClientToScreen", B, H, P)
get_dpi = bind(U, "GetDpiForWindow", U32, H)
permonitor = bind(U, "SetThreadDpiAwarenessContext", H, H)
send = bind(U, "SendMessageTimeoutW", LONG_PTR, H, U32, PTR, LONG_PTR, U32, U32, P)
move = bind(U, "SetWindowPos", B, H, H, I, I, I, I, U32)
get_attribute = bind(DWM, "DwmGetWindowAttribute", I, H, U32, P, U32)
print_window = bind(U, "PrintWindow", B, H, H, U32)
dc_create = bind(G, "CreateCompatibleDC", H, H)
dc_destroy = bind(G, "DeleteDC", B, H)
make_dib = bind(G, "CreateDIBSection", H, H, P, U32, P, H, U32)
select = bind(G, "SelectObject", H, H, H)
delete = bind(G, "DeleteObject", B, H)
create = bind(K, "CreateProcessW", B, S, W, P, P, B, U32, P, S, P, P)
wait_process = bind(K, "WaitForSingleObject", U32, H, U32)
exit_code = bind(K, "GetExitCodeProcess", B, H, P)
terminate = bind(K, "TerminateProcess", B, H, U32)
close = bind(K, "CloseHandle", B, H)

WM_NCHITTEST, DOWN, UP, DOUBLE = 0x84, 0xA1, 0xA2, 0xA3
CAPTION, MIN, MAX, CLOSE = 2, 8, 9, 20
WM_SYSCOMMAND, SC_RESTORE = 0x112, 0xF120
NOACTIVATE_MOVE = 0x0001 | 0x0004 | 0x0010  # NOSIZE | NOZORDER | NOACTIVATE
NOACTIVATE_RESIZE = 0x0002 | 0x0004 | 0x0010  # NOMOVE | NOZORDER | NOACTIVATE


def checked(value):
    if not value:
        raise c.WinError(c.get_last_error())
    return value


def require(test, reason):
    if not test:
        raise AssertionError(reason)


def until(test, timeout, reason):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        result = test()
        if result:
            return result
        time.sleep(0.08)
    raise TimeoutError(reason)


def launch(exe, home, desk_name):
    # The app probes Docker at startup, so both of its search roots are empty.
    keys = ("SystemRoot", "SystemDrive", "WINDIR", "ProgramFiles(x86)", "OS",
            "PROCESSOR_ARCHITECTURE", "NUMBER_OF_PROCESSORS", "COMSPEC", "PATHEXT")
    env = {k: os.environ[k] for k in keys if k in os.environ}
    for key in ("HOME", "USERPROFILE", "LOCALAPPDATA", "APPDATA", "TEMP", "TMP",
                "ProgramFiles", "ProgramData", "LABRELAY_HOME", "CODEX_HOME",
                "CLAUDE_CONFIG_DIR", "WEBVIEW2_USER_DATA_FOLDER"):
        p = home / key
        p.mkdir()
        env[key] = str(p)
    if os.environ.get("LABRELAY_CLAUDE_TEST"):
        cli=Path(os.environ["LABRELAY_CLAUDE_TEST"]).resolve()
        require(cli.name.lower()=="claude.exe" and cli.is_file(),"Expected the installed Claude Code CLI")
        bundle=home/"LOCALAPPDATA/Claude-Data/claude_pzs8sxrjxfjjc/claude-code/2.1.352/0123456789ab"
        bundle.mkdir(parents=True)
        shutil.copyfile(cli,bundle/"claude.exe")
    env.update(
        PATH=str(Path(env["SystemRoot"]) / "System32"),
        HTTP_PROXY="http://127.0.0.1:9", HTTPS_PROXY="http://127.0.0.1:9",
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=(
            "--disable-background-networking --disable-backgrounding-occluded-windows "
            "--disable-renderer-backgrounding --disable-background-timer-throttling "
            "--disable-features=CalculateNativeWinOcclusion --disable-gpu "
            "--proxy-server=http://127.0.0.1:9 --proxy-bypass-list=labrelay.localhost"
        ),
    )
    entries = sorted(env.items(), key=lambda pair: pair[0].upper())
    block = c.create_unicode_buffer("".join(f"{k}={v}\0" for k, v in entries) + "\0")
    start = StartInfo()
    start.cb = c.sizeof(start)
    start.desktop = desk_name
    info = ProcessInfo()
    line = c.create_unicode_buffer(f'"{exe}"')
    # Don't inherit any handles from the developer's shell.
    checked(create(str(exe), line, None, None, False, 0x400, block, str(home),
                   c.byref(start), c.byref(info)))
    close(info.thread)
    return info


def box(hwnd, client=False):
    r = wt.RECT()
    checked((get_client if client else window_rect)(hwnd, c.byref(r)))
    if client:
        p = wt.POINT(0, 0)
        checked(screen_point(hwnd, c.byref(p)))
        return [p.x, p.y, r.right, r.bottom]
    return [r.left, r.top, r.right-r.left, r.bottom-r.top]


def owner(hwnd):
    pid = U32()
    get_pid(hwnd, c.byref(pid))
    return pid.value


def open_to_all(desktop):
    """The sandbox of Codex runs its commands as another user, who has to be let into a hidden desktop of ours."""
    A = c.WinDLL("advapi32", use_last_error=True)
    A.InitializeSecurityDescriptor.argtypes = [P, U32]
    A.SetSecurityDescriptorDacl.argtypes = [P, wt.BOOL, P, wt.BOOL]
    U.SetUserObjectSecurity.argtypes = [H, c.POINTER(U32), P]
    empty = c.create_string_buffer(64)
    checked(A.InitializeSecurityDescriptor(empty, 1) and A.SetSecurityDescriptorDacl(empty, True, None, False))
    checked(U.SetUserObjectSecurity(desktop, c.byref(U32(4)), empty))
    return desktop


def capture(hwnd):
    _, _, w, h = box(hwnd)
    require(100 < w <= 12800 and 100 < h <= 8192, "Invalid window dimensions")
    info = BitmapInfo(c.sizeof(BitmapInfo), w, -h, 1, 32)
    bits = P()
    dc = checked(dc_create(None))
    try:
        bitmap = checked(make_dib(dc, c.byref(info), 0, c.byref(bits), None, 0))
        old = checked(select(dc, bitmap))
        try:
            # Capture only the named test window. No desktop/DC readback.
            checked(print_window(hwnd, dc, 2))  # PW_RENDERFULLCONTENT
            return Image.frombytes("RGB", (w, h), c.string_at(bits, w*h*4), "raw", "BGRX")
        finally:
            select(dc, old)
            delete(bitmap)
    finally:
        dc_destroy(dc)


class Probe:
    def __init__(self, desktop, process):
        self.desktop = desktop
        self.process = process
        self.parent = until(self.find_window, 25, "No visible LabTwin window on private desktop")
        name = c.create_unicode_buffer(64)
        checked(class_name(self.parent, name, len(name)))
        if name.value == "#32770":
            self.owned(self.parent)
            capture(self.parent).save(ROOT / "build" / "window-probe-debug.png")
            raise AssertionError("Startup dialog instead of main window; see window-probe-debug.png")
        self.frames = until(self.hit_windows, 6, "Missing the four native frame hit windows")
        self.top = max(self.frames, key=lambda hwnd: box(hwnd)[2] * box(hwnd)[3])
        self.dpi = max(96, get_dpi(self.parent))
        self.scale = (self.dpi + 48) // 96
        self.metrics = {"dpi": self.dpi, "frame_count": len(self.frames), "hits": {}}

    def owned(self, hwnd):
        require(wait_process(self.process.process, 0) == 258 and owner(hwnd) == self.process.pid,
                "Test window ownership changed, aborting")

    def find_window(self):
        require(wait_process(self.process.process, 0) == 258, "Test copy exited at startup")
        matches = []

        @CB
        def visit(hwnd, _):
            if owner(hwnd) == self.process.pid and visible(hwnd):
                title = c.create_unicode_buffer(256)
                window_text(hwnd, title, len(title))
                if title.value.startswith("LabTwin"):
                    matches.append(hwnd)
            return True

        c.set_last_error(0)
        if not enum_windows(self.desktop, visit, 0) and c.get_last_error():
            raise c.WinError(c.get_last_error())
        return matches[0] if matches else None

    def hit_windows(self):
        hits = []
        prev = None
        while prev := find_child(self.parent, prev, "LabTwinFrameHit", None):
            self.owned(prev)
            hits.append(prev)
        return hits if len(hits) == 4 else None

    def message(self, hwnd, kind, wparam, lparam=0):
        self.owned(hwnd)
        result = PTR()
        checked(send(hwnd, kind, wparam, lparam, 2, 2500, c.byref(result)))
        return result.value

    def point(self, x, y):
        pos = wt.POINT(x, y)
        checked(screen_point(self.parent, c.byref(pos)))
        return (pos.x & 65535) | ((pos.y & 65535) << 16)

    def hit(self, label, x, y, expected):
        packed = self.point(x, y)
        child = at_point(self.parent, wt.POINT(x, y), 1)  # skip invisible
        if expected == 1:
            require(child not in self.frames, "Frame overlaps WebView content")
            child = self.top  # check that the frame itself would return HTCLIENT below the strip
        else:
            require(child in self.frames, f"{label}: frame does not cover the intended position")
        actual = self.message(child, WM_NCHITTEST, 0, packed)
        require(actual == expected, f"{label}: expected hit {expected}, got {actual}")
        self.metrics["hits"][label] = actual
        return packed

    def button(self, code):
        w = box(self.parent, True)[2]
        x = w - {CLOSE: 23, MAX: 69, MIN: 115}[code] * self.scale
        pos = self.hit({CLOSE: "close", MAX: "maximize", MIN: "minimize"}[code], x, 16*self.scale, code)
        self.message(self.top, DOWN, code, pos)
        self.message(self.top, UP, code, pos)

    def picture(self, label):
        def ready():
            self.owned(self.parent)
            image = capture(self.parent)
            # A successful PrintWindow call may still return a blank compositor frame.
            low, high = image.convert("L").getextrema()
            if high - low < 45:
                return None
            band = image.crop((6, 5, image.width - 6, 32 * self.scale)).convert("L")
            if band.getextrema()[1] - band.getextrema()[0] < 35:
                return None
            return image

        time.sleep(1.8 if label=="normal" and os.environ.get("LABRELAY_CLAUDE_TEST") else 0.55)
        image = until(ready, 8, "PrintWindow did not produce a visible client and title bar")
        image.save(ROOT / "build" / f"window-{label}.png")
        self.metrics[label] = {"width": image.width, "height": image.height}

    def run(self):
        normal = box(self.parent)
        client = box(self.parent, True)
        x, y, w, h = normal
        dwm = wt.RECT()
        if get_attribute(self.parent, 9, c.byref(dwm), c.sizeof(dwm)) == 0:
            self.metrics["dwm"] = [dwm.left, dwm.top, dwm.right-dwm.left, dwm.bottom-dwm.top]
        window_style = style(self.parent, -16)
        # The custom frame keeps WS_CAPTION for snapping and system animations.
        self.metrics.update(outer=normal, client=client, native_header=client[1]-y,
                            caption_style=window_style & 0xC00000 == 0xC00000,
                            resizable=bool(window_style & 0x40000))
        require(normal == client, f"Non-client frame still present: {normal} vs {client}")
        bar = 32 * self.scale
        require(box(self.top) == [x, y, w, bar], f"Unexpected title geometry {box(self.top)}")
        self.hit("caption", w//2, bar//2, CAPTION)
        self.hit("content", w//2, bar+1, 1)
        self.hit("topLeft", 1, 1, 13)
        self.hit("left", 1, h//2, 10)
        self.hit("right", w-1, h//2, 11)
        self.hit("bottom", w//2, h-1, 15)
        self.picture("normal")

        # A real drag enters the OS modal mouse loop. Instead check HTCAPTION and
        # an unactivated move on the same monitor. Never move the user's cursor.
        self.owned(self.parent)
        checked(move(self.parent, None, x+15, y+12, 0, 0, NOACTIVATE_MOVE))
        until(lambda: box(self.parent)[:2] == [x+15,y+12], 3, "Move failed")
        self.hit("movedCaption", w//2, bar//2, CAPTION)
        self.owned(self.parent)
        checked(move(self.parent, None, x, y, 0, 0, NOACTIVATE_MOVE))
        small = [round(self.dpi*500/96), round(self.dpi*390/96)]
        self.owned(self.parent)
        checked(move(self.parent, None, 0, 0, *small, NOACTIVATE_RESIZE))
        until(lambda: box(self.parent)[2:] == small, 4, "Resize failed")
        self.hit("compactClose", small[0]-23*self.scale, bar//2, CLOSE)
        self.picture("compact")
        self.owned(self.parent)
        checked(move(self.parent, None, 0, 0, w, h, NOACTIVATE_RESIZE))
        until(lambda: box(self.parent) == normal, 4, "Resize back to initial dimensions failed")

        self.button(MAX)
        until(lambda: maximized(self.parent), 4, "Maximize failed")
        self.picture("maximized")
        self.button(MAX)
        until(lambda: not maximized(self.parent) and box(self.parent) == normal, 4, "Restore failed")
        for target in (True, False):
            pos = self.hit("doubleCaption", w//2, bar//2, CAPTION)
            self.message(self.top, DOUBLE, CAPTION, pos)
            until(lambda: bool(maximized(self.parent)) == target, 4, "Double-click did not toggle maximize")

        self.button(MIN)
        until(lambda: minimized(self.parent), 4, "Minimize failed")
        self.message(self.parent, WM_SYSCOMMAND, SC_RESTORE)
        until(lambda: not minimized(self.parent) and box(self.parent) == normal, 4, "Minimized restore failed")
        self.picture("restored")
        self.button(CLOSE)
        require(wait_process(self.process.process, 6000) == 0, "Close button did not exit")
        exit_status = U32()
        checked(exit_code(self.process.process, c.byref(exit_status)))
        require(exit_status.value == 0, "Test app reported a failure")
        self.metrics.update(move="HTCAPTION + SetWindowPos", double_click=True, restore=True,
                            minimize=True, close=True)
        return self.metrics


def test_desktop(private, name, executable, home):
    checked(set_desk(private))  # binds only this worker thread; never calls SwitchDesktop
    checked(permonitor(-4))  # Per-monitor V2 pixel coordinates
    proc = launch(executable, home, name)
    try:
        return Probe(private, proc).run()
    finally:
        # Only the exact process handle returned by this test's CreateProcess.
        if wait_process(proc.process, 0) == 258:
            terminate(proc.process, 1)
            wait_process(proc.process, 3000)
        close(proc.process)


@contextmanager
def disposable_desktop(prefix):
    # The browser's crash handler can hold its temp file for several seconds
    # after all windows have closed. Never mask a failed test with that error.
    tmp=tempfile.TemporaryDirectory(prefix=prefix)
    try:yield tmp.name
    finally:
        for n in range(8):
            try:
                tmp.cleanup()
                break
            except PermissionError as problem:
                if n==7:
                    print("Temporary WebView profile still locked:",problem.winerror)
                    break
                time.sleep(.75)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path, nargs="?", default=ROOT / "dist" / "public" / "LabTwin.exe")
    source = parser.parse_args().exe.resolve(strict=True)
    require(source.is_file() and source.suffix.lower() == ".exe", "Pass the LabTwin Windows EXE")
    (ROOT / "build").mkdir(exist_ok=True)
    with disposable_desktop(prefix="labrelay-window-") as temp:
        home = Path(temp)
        exe = home / "LabTwin.exe"
        shutil.copyfile(source, exe)
        name = "LabTwinProbe-" + uuid.uuid4().hex
        desktop = checked(create_desk(name, None, None, 0, 0x8F, None))
        try:
            with ThreadPoolExecutor(max_workers=1) as worker:
                metrics = worker.submit(test_desktop, desktop, name, exe, home).result(timeout=65)
            print(json.dumps(metrics, ensure_ascii=False))
        finally:
            close_desk(desktop)
            # Wait for the child WebView runtime to release the private profile.
            time.sleep(1.2)


if __name__ == "__main__":
    main()
