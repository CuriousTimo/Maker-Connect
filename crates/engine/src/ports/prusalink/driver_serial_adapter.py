import types
from pathlib import PurePosixPath

from prusa.connect.printer.conditions import Condition
from prusa.link.serial import serial_adapter as module
from prusa.link.serial.serial import SerialException
from prusa.link.printer_adapter.structures.module_data_classes import Port
from prusa.link.serial.serial_adapter import PortAdapter, SerialAdapter

# PrusaLink's own SerialAdapter through a list of operations per case, with what its tests patch
# (`tests/test_serial_adapter.py`) given by the case's world: `Serial` opens a fake port per path
# that answers the case's lines, `Thread` logs and runs a port detector at its start (the read
# thread is not started), `sleep` logs, `time` is the case's clock (each readline adds the
# world's `tick`), `glob.glob`, `os.path.realpath`, `os.readlink`, `Path.resolve`,
# `get_usb_printers` and `util.find_spec('wiringpi')` answer from the world. A fresh `SERIAL`
# condition per case. After each operation: the error, if any, the log since the last one, and
# the state.
request = json.load(sys.stdin)


def error(exc):
    return [type(exc).__name__, str(exc)]


def run_case(case):
    world = case["world"]
    log = []
    clock = [1000.25]
    holder = {}

    module.time = lambda: clock[0]
    module.sleep = lambda seconds: log.append(["sleep", seconds])
    module.prctl_name = lambda: None

    class Thread:
        def __init__(self, target=None, args=(), name=None, daemon=None):
            self.target, self.args, self.name = target, args, name
            log.append(["thread", name, bool(daemon)])

        def start(self):
            log.append(["start", self.name])
            if self.name == "port_detector":
                self.target(*self.args)

        def join(self):
            log.append(["join", self.name])

    module.Thread = Thread

    class FakeSerial:
        def __init__(self, port, baudrate, timeout):
            self.path = port
            spec = world["serials"].get(port, {})
            log.append(["open", port, baudrate, timeout])
            if spec.get("open_error"):
                raise SerialException(spec["open_error"])
            self.lines = list(spec.get("lines", []))
            self.write_error = spec.get("write_error")
            self.is_open = True
            self.dtr_values = []

        def write(self, data):
            if self.write_error:
                raise OSError(self.write_error)
            log.append(["write", self.path, data.decode("latin-1")])

        def readline(self):
            log.append(["readline", self.path])
            clock[0] += world.get("tick", 0)
            if not self.lines:
                adapter = holder.get("adapter")
                if adapter is not None:
                    adapter.running = False
                return b""
            line = self.lines.pop(0)
            if isinstance(line, dict):
                raise {"OSError": OSError, "SerialException": SerialException}[line["error"]](
                    line["message"])
            return line.encode("latin-1")

        def close(self):
            log.append(["close", self.path])
            self.is_open = False

        @property
        def dtr(self):
            return None

        @dtr.setter
        def dtr(self, value):
            log.append(["dtr", self.path, value])

    module.Serial = FakeSerial
    module.glob = types.SimpleNamespace(glob=lambda pattern: list(world["globs"].get(pattern, [])))

    def readlink(path):
        if path in world["readlink"]:
            return world["readlink"][path]
        raise FileNotFoundError(2, "No such file or directory")

    module.os = types.SimpleNamespace(
        readlink=readlink,
        path=types.SimpleNamespace(realpath=lambda path: world["realpath"].get(path, path)))

    class FakePath(PurePosixPath):
        def resolve(self):
            return FakePath(world["resolve"].get(str(self), str(self)))

    module.Path = FakePath
    module.get_usb_printers = lambda: [
        types.SimpleNamespace(path=path, serial_number=sn) for path, sn in world["usb"]]

    class WiringPi:
        OUTPUT, HIGH, LOW = "OUTPUT", "HIGH", "LOW"

        @staticmethod
        def wiringPiSetupGpio():
            log.append(["wiringpi", "setup_gpio"])

        @staticmethod
        def pinMode(pin, mode):
            log.append(["wiringpi", "pin_mode", pin, mode])

        @staticmethod
        def digitalWrite(pin, value):
            log.append(["wiringpi", "digital_write", pin, value])

    if world.get("wiringpi"):
        sys.modules["wiringpi"] = WiringPi
        module.util = types.SimpleNamespace(find_spec=lambda name: object())
    else:
        sys.modules.pop("wiringpi", None)
        module.util = types.SimpleNamespace(find_spec=lambda name: None)

    serial_condition = Condition("Port", "Serial device does not exist", priority=570)
    module.SERIAL = serial_condition

    class Parser:
        def decide(self, line):
            log.append(["decide", line])

    def port_state(port):
        return {"path": port.path, "is_rpi_port": port.is_rpi_port, "checked": port.checked,
                "usable": port.usable, "selected": port.selected,
                "description": port.description, "baudrate": port.baudrate,
                "timeout": port.timeout, "sn": port.sn}

    state_of = {}

    def state():
        adapter = holder.get("adapter")
        result = {}
        if adapter is not None:
            data = adapter.data
            serial = adapter.serial
            result = {
                "ports": [port_state(port) for port in data.ports],
                "using_port": None if data.using_port is None else data.using_port.path,
                "reset_disabling": data.reset_disabling,
                "resets_enabled": data.resets_enabled,
                "serial": None if serial is None else [serial.path, serial.is_open],
                "running": adapter.running,
            }
        if "port" in state_of:
            result["port"] = port_state(state_of["port"])
        result["condition"] = serial_condition.state.name
        return result

    SerialAdapter._MCSingleton__instance = None
    model = types.SimpleNamespace()
    steps = []
    try:
        adapter = SerialAdapter(Parser(), model, configured_port=world["configured_port"],
                                baudrate=115200, timeout=2,
                                reset_disabling=world["reset_disabling"])
        holder["adapter"] = adapter
        adapter.failed_signal.connect(lambda sender: log.append(["failed"]), weak=False)
        adapter.renewed_signal.connect(lambda sender: log.append(["renewed"]), weak=False)
        result = None
    except Exception as exc:  # pylint: disable=broad-except
        result = error(exc)
    steps.append(json.loads(json.dumps([result, log, state()])))  # a copy of this moment
    log.clear()

    for op in case["ops"]:
        kind = op[0]
        try:
            result = None
            if kind == "get_info":
                port = Port(path=op[1], baudrate=115200, timeout=2, is_rpi_port=False)
                state_of["port"] = port
                port_adapter = PortAdapter(port)
                port_adapter.serial = FakeSerial(op[1], 115200, 2)
                SerialAdapter._get_info(port_adapter)
            elif kind == "detect":
                port = Port(path=op[1], baudrate=115200, timeout=2, is_rpi_port=op[2])
                state_of["port"] = port
                SerialAdapter._detect(PortAdapter(port))
            elif kind == "is_rpi_port":
                result = SerialAdapter.is_rpi_port(op[1])
            elif kind == "reopen":
                result = adapter._reopen()
            elif kind == "write":
                adapter.write(op[1].encode("latin-1"))
            elif kind == "disable_dtr_resets":
                adapter.disable_dtr_resets()
            elif kind == "enable_dtr_resets":
                adapter.enable_dtr_resets()
            elif kind == "resets_enabled":
                adapter.data.resets_enabled = op[1]
            elif kind == "reset_client":
                adapter.reset_client()
            elif kind == "close":
                adapter.close()
            elif kind == "renew":
                results = list(op[2])

                def reopen():
                    log.append(["reopen"])
                    if not results:
                        adapter.running = False
                        return False
                    return results.pop(0)

                adapter._reopen = reopen
                adapter._renew_serial_connection(starting=op[1])
                del adapter._reopen
            elif kind == "read":
                adapter._renew_serial_connection = \
                    lambda starting=False: log.append(["renew", starting])
                adapter._read_continually()
                del adapter._renew_serial_connection
            elif kind == "running":
                adapter.running = op[1]
            elif kind == "power_panic_observed":
                adapter.power_panic_observed()
            elif kind == "power_panic_unblock":
                adapter.power_panic_unblock()
            elif kind == "stop":
                adapter.stop()
        except Exception as exc:  # pylint: disable=broad-except
            result = error(exc)
        steps.append(json.loads(json.dumps([result, log, state()])))  # a copy of this moment
        log.clear()
    return steps


print(json.dumps([run_case(case) for case in request["cases"]]))
