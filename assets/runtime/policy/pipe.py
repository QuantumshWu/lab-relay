"""Connects its own input and output with the robot. The desktop program starts it with `docker exec -i`."""
import os
import socket
import threading
import time


def connect(path="/run/labtwin/pipe.sock"):
    for _ in range(60):  # The robot may just be starting.
        link=socket.socket(socket.AF_UNIX,socket.SOCK_STREAM)
        try:
            link.connect(path)
            return link
        except OSError:
            link.close()
            time.sleep(.5)
    raise SystemExit("the robot does not answer")


def main():
    link=connect()
    def down():
        while data:=os.read(0,1<<16):link.sendall(data)
        link.shutdown(socket.SHUT_WR)
    threading.Thread(target=down,daemon=True).start()
    while data:=link.recv(1<<16):
        while data:data=data[os.write(1,data):]
    os._exit(0)  # The other thread still waits for input.


if __name__=="__main__":main()
