# Drags the pointer over a Wayland desktop that has virtual pointers, as wlroots' have:
#   drag.py <x> <y> <x> <y>... in steps from place to place with the left button held.
# STAY=1 leaves it held for a while at the end, for a picture.
import os, socket, struct, sys, time

wire = socket.socket(socket.AF_UNIX)
wire.connect(os.path.join(os.environ['XDG_RUNTIME_DIR'], os.environ['WAYLAND_DISPLAY']))
WIDTH, HEIGHT = 1280, 720


def send(to, what, *args):
    body = b''
    for arg in args:
        if isinstance(arg, str):
            text = arg.encode() + b'\0'
            body += struct.pack('I', len(text)) + text + b'\0' * (-len(text) % 4)
        else:
            body += struct.pack('I', arg)
    wire.sendall(struct.pack('IHH', to, what, 8 + len(body)) + body)


send(1, 1, 2)  # the registry is 2
send(1, 0, 3)  # and 3 says when it told everything
data, manager = b'', None
while manager is None:
    data += wire.recv(65536)
    while len(data) >= 8:
        who, what, size = struct.unpack('IHH', data[:8])
        if len(data) < size:
            break
        body, data = data[8:size], data[size:]
        if who == 2 and what == 0:
            name, length = struct.unpack('II', body[:8])
            if body[8:8 + length - 1] == b'zwlr_virtual_pointer_manager_v1':
                manager = name
send(2, 0, manager, 'zwlr_virtual_pointer_manager_v1', 1, 4)
send(4, 0, 0, 5)  # a pointer of any seat, which is 5


def move(x, y):
    send(5, 1, int(time.time() * 1000) & 0xffffffff, int(x), int(y), WIDTH, HEIGHT)
    send(5, 4)
    time.sleep(0.02)


def button(down):
    send(5, 2, int(time.time() * 1000) & 0xffffffff, 0x110, down)
    send(5, 4)
    time.sleep(0.1)


places = list(zip(*[iter(map(float, sys.argv[1:]))] * 2))
move(*places[0])
button(1)
for (ax, ay), (bx, by) in zip(places, places[1:]):
    for step in range(1, 13):
        move(ax + (bx - ax) * step / 12, ay + (by - ay) * step / 12)
time.sleep(float(os.environ.get('STAY', 0.1)))
button(0)
time.sleep(0.1)
