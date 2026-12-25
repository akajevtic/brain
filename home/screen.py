"""Mouse, keyboard and screenshots for the brain. Windows only.

  python screen.py shot                    save a screenshot, print its path and size
  python screen.py window "title"          only the window with this in its title, also behind others
  python screen.py click X Y [right|double]
  python screen.py move X Y
  python screen.py scroll N                wheel notches, negative = down
  python screen.py type "text"
  python screen.py key ctrl+c              also enter, tab, esc, win, alt+f4, f5 ...
  python screen.py test                    self-check

X Y are pixels of the screenshot, not of the screen. The tool converts.
"""
import ctypes, pathlib, sys, tempfile, time
from ctypes import wintypes

user32 = ctypes.windll.user32
user32.SetProcessDPIAware()  # without this, clicks land off target on scaled displays

MAX_W = 1568  # screenshots are shrunk to this width so the model sees them unscaled
SHOT = pathlib.Path(__file__).with_name("screen.png")  # shortcut: primary monitor only, add all_screens=True for more

KEYS = {"enter": 0x0D, "tab": 0x09, "esc": 0x1B, "space": 0x20, "backspace": 0x08, "delete": 0x2E,
        "home": 0x24, "end": 0x23, "pageup": 0x21, "pagedown": 0x22, "left": 0x25, "up": 0x26,
        "right": 0x27, "down": 0x28, "ctrl": 0x11, "alt": 0x12, "shift": 0x10, "win": 0x5B}
KEYS.update({f"f{n}": 0x6F + n for n in range(1, 13)})
EXTENDED = {0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x2E, 0x5B}  # else Windows reads them as numpad keys


def scale(screen_w):
    return min(1.0, MAX_W / screen_w)


def to_screen(x, y, screen_w):
    s = scale(screen_w)
    return round(x / s), round(y / s)


def parse_combo(combo):
    vks = []
    for name in combo.lower().split("+"):
        if name in KEYS:
            vks.append(KEYS[name])
        elif len(name) == 1 and name.isalnum():
            vks.append(ord(name.upper()))
        else:
            raise SystemExit(f"unknown key: {name}")
    return vks


class KEYBDINPUT(ctypes.Structure):
    _fields_ = [("wVk", wintypes.WORD), ("wScan", wintypes.WORD), ("dwFlags", wintypes.DWORD),
                ("time", wintypes.DWORD), ("dwExtraInfo", ctypes.c_void_p)]


class MOUSEINPUT(ctypes.Structure):  # unused, but it gives the union the size Windows expects
    _fields_ = [("dx", wintypes.LONG), ("dy", wintypes.LONG), ("mouseData", wintypes.DWORD),
                ("dwFlags", wintypes.DWORD), ("time", wintypes.DWORD), ("dwExtraInfo", ctypes.c_void_p)]


class INPUT(ctypes.Structure):
    class U(ctypes.Union):
        _fields_ = [("ki", KEYBDINPUT), ("mi", MOUSEINPUT)]
    _anonymous_ = ("u",)
    _fields_ = [("type", wintypes.DWORD), ("u", U)]


def send_key(vk=0, scan=0, flags=0):
    inp = INPUT(type=1, ki=KEYBDINPUT(vk, scan, flags, 0, None))
    user32.SendInput(1, ctypes.byref(inp), ctypes.sizeof(INPUT))


def press(vks):
    for vk in vks:
        send_key(vk, flags=vk in EXTENDED)
    for vk in reversed(vks):
        send_key(vk, flags=2 | (vk in EXTENDED))  # 2 = key up


def type_text(text):
    for ch in text:
        if ch == "\n":
            press([KEYS["enter"]])
            continue
        units = ch.encode("utf-16-le")  # emoji and the like are two units
        for i in range(0, len(units), 2):
            unit = int.from_bytes(units[i:i + 2], "little")
            send_key(scan=unit, flags=4)      # 4 = unicode character
            send_key(scan=unit, flags=4 | 2)
        time.sleep(0.005)


def move(x, y):
    user32.SetCursorPos(*to_screen(x, y, user32.GetSystemMetrics(0)))


def click(x, y, how="left"):
    move(x, y)
    time.sleep(0.05)
    down, up = (0x8, 0x10) if how == "right" else (0x2, 0x4)
    for _ in range(2 if how == "double" else 1):
        user32.mouse_event(down, 0, 0, 0, 0)
        user32.mouse_event(up, 0, 0, 0, 0)
        time.sleep(0.05)


def shot():
    from PIL import ImageGrab
    img = ImageGrab.grab()
    s = scale(img.width)
    if s < 1:
        img = img.resize((round(img.width * s), round(img.height * s)))
    img.save(SHOT)
    print(f"{SHOT} {img.width}x{img.height}")


def window(title):
    from PIL import ImageGrab
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def look(hwnd, _):
        text = ctypes.create_unicode_buffer(256)
        user32.GetWindowTextW(hwnd, text, 256)
        if user32.IsWindowVisible(hwnd) and title.lower() in text.value.lower():
            found.append((hwnd, text.value))
        return True

    user32.EnumWindows(look, 0)
    if not found:
        raise SystemExit(f"no visible window with {title!r} in its title")
    path = pathlib.Path(tempfile.gettempdir()) / f"window-{found[0][0]}.png"
    img = ImageGrab.grab(window=found[0][0])
    img.save(path)
    print(f"{path} {img.width}x{img.height} {found[0][1]!r}")


def test():
    assert scale(1280) == 1.0 and to_screen(100, 50, 1280) == (100, 50)
    assert to_screen(784, 392, 3136) == (1568, 784)  # half-size screenshot, double the click
    assert parse_combo("ctrl+shift+s") == [0x11, 0x10, ord("S")]
    assert parse_combo("F5") == [0x74] and parse_combo("alt+f4") == [0x12, 0x73]
    assert ctypes.sizeof(INPUT) == (40 if ctypes.sizeof(ctypes.c_void_p) == 8 else 28)
    print("ok")


if __name__ == "__main__":
    cmd, *args = sys.argv[1:] or ["help"]
    if cmd == "shot":
        shot()
    elif cmd == "window":
        window(args[0])
    elif cmd == "click":
        click(int(args[0]), int(args[1]), *args[2:3])
    elif cmd == "move":
        move(int(args[0]), int(args[1]))
    elif cmd == "scroll":
        user32.mouse_event(0x800, 0, 0, int(args[0]) * 120, 0)
    elif cmd == "type":
        type_text(" ".join(args))
    elif cmd == "key":
        press(parse_combo(args[0]))
    elif cmd == "test":
        test()
    else:
        print(__doc__)
