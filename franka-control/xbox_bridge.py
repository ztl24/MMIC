"""Read an Xbox controller on Windows through pygame/SDL and print JSON lines.

This sidecar only reports raw controller state. All deadzone, mapping, limits
and safety decisions are enforced in the Rust realtime worker.
"""
import json
import os
import sys
import time

os.environ.setdefault("PYGAME_HIDE_SUPPORT_PROMPT", "1")
os.environ.setdefault("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1")

try:
    import pygame
except Exception as exc:  # pragma: no cover - reported to the Rust parent
    sys.stdout.write(json.dumps({"connected": False, "error": "pygame import failed: " + str(exc)}) + "\n")
    sys.stdout.flush()
    raise SystemExit(1)


def emit(payload):
    sys.stdout.write(json.dumps(payload, separators=(",", ":")) + "\n")
    sys.stdout.flush()


pygame.init()
# The Rust jogger requests joystick input only. Close the unused audio stream
# before reporting a connected pad, keeping the same SDL input setup.
if "--no-mixer" in sys.argv[1:]:
    pygame.mixer.quit()
joystick = None
name = ""

# Raw SDL indices for this Bluetooth Xbox controller (verified via
# pygame._sdl2.controller mapping):
# axes: 0 LX, 1 LY, 2 RX, 3 RY, 4 LT, 5 RT
# buttons: 0 A, 1 B, 2 X, 3 Y, 4 Back, 5 Guide, 6 Start, 7 LS,
#          8 RS, 9 LB, 10 RB, 11..14 D-pad up/down/left/right

while True:
    try:
        pygame.event.pump()
        if joystick is None:
            pygame.joystick.quit()
            pygame.joystick.init()
            if pygame.joystick.get_count() < 1:
                emit({"connected": False})
                time.sleep(0.15)
                continue
            joystick = pygame.joystick.Joystick(0)
            joystick.init()
            name = joystick.get_name()
        elif pygame.joystick.get_count() < 1:
            raise pygame.error("controller disconnected")

        axes = [float(joystick.get_axis(i)) for i in range(6)]
        buttons = [bool(joystick.get_button(i)) for i in range(16)]
        emit({
            "connected": True,
            "name": name,
            "lx": axes[0], "ly": axes[1], "rx": axes[2], "ry": axes[3],
            "lt": axes[4], "rt": axes[5],
            "a": buttons[0], "b": buttons[1], "x": buttons[2], "y": buttons[3],
            "back": buttons[4], "start": buttons[6], "ls": buttons[7], "rs": buttons[8],
            "lb": buttons[9], "rb": buttons[10],
            "dpup": buttons[11], "dpdown": buttons[12], "dpleft": buttons[13], "dpright": buttons[14],
        })
    except Exception as exc:
        emit({"connected": False, "name": "", "error": str(exc)})
        joystick = None
        time.sleep(0.15)
        continue

    # 50 Hz is plenty for a human thumbstick and keeps the sidecar's CPU and
    # scheduling footprint away from the 1 kHz FCI control loop.
    time.sleep(0.02)
