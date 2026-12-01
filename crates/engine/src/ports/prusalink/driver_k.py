import types
from unittest.mock import MagicMock, patch

import pyric  # type: ignore

from prusa.link.conditions import LAN
from prusa.link.printer_adapter import ip_updater as module
from prusa.link.printer_adapter.ip_updater import IPUpdater

# Section K: PrusaLink's own IPUpdater (`printer_adapter/ip_updater.py`, `171148ce`), one per case,
# made as `tests/test_ip_updater.py`'s `updater` fixture makes it, with the module calls patched as
# its tests patch them (`get_local_ip`, `get_local_ip6`, `socket.gethostname`, pyric's `pyw` as
# `fake_pyw` does, one answer per interface) and `time` a fixed clock. The serial queue logs each
# message and confirms it, or not (then `wait_for_instruction` runs until `time()` passes the
# timeout: the clock steps by the case's step on each call). Per op: the result or the error, the
# messages, the signals, the data (without `update_ip_on`) and `LAN`'s state.
request = json.load(sys.stdin)

# pyric is stubbed (`driver_common.py`): its `error` is an exception class and `Card` a
# `(phy, dev, ifindex)` tuple, as in pyric itself; every `pyw` call is patched per case.
pyric.error = type("error", (EnvironmentError,), {})
module.Card = lambda phy, dev, ifindex: types.SimpleNamespace(phy=phy, dev=dev, ifindex=ifindex)


def run_case(case):
    log = []
    clock = [1000.0]
    env = case["env"]

    def time():
        clock[0] += case["step"]
        return clock[0]

    class Queue:
        def enqueue_one(self, instruction, to_front=False):
            log.append(["enqueue", instruction.message, to_front, instruction.to_checksum])
            if case["confirm"]:
                instruction.sent()
                instruction.confirm()

    def answer(value):
        if isinstance(value, list) and len(value) == 2 and value[0] == "error":
            raise OSError(value[1])
        return value

    def ifaddrget(card):
        value = env["nics"][card.dev]["ips"]
        if value == "error":
            raise pyric.error(1, "x")
        return value

    def macget(card):
        value = env["nics"][card.dev]["mac"]
        if value == "error":
            raise pyric.error(1, "x")
        return value

    def link(card):
        value = env["nics"][card.dev]["link"]
        if value == "error":
            raise pyric.error(1, "x")
        return None if value is None else {"ssid": bytes.fromhex(value)}

    ips = list(env["ip"])
    ip6s = list(env["ip6"])
    previous = LAN._state
    patches = [
        patch.object(module, "time", side_effect=time),
        patch.object(module, "get_local_ip", side_effect=lambda: answer(ips.pop(0))),
        patch.object(module, "get_local_ip6", side_effect=lambda: answer(ip6s.pop(0))),
        patch.object(module.socket, "gethostname", return_value=env["hostname"]),
        patch.multiple(
            module.pyw,
            interfaces=MagicMock(side_effect=lambda: list(env["nics"])),
            ifaddrget=MagicMock(side_effect=ifaddrget),
            macget=MagicMock(side_effect=macget),
            iswireless=MagicMock(side_effect=lambda nic: env["nics"][nic]["wireless"]),
            getcard=MagicMock(side_effect=lambda nic: types.SimpleNamespace(dev=nic)),
            link=MagicMock(side_effect=link)),
    ]
    steps = []
    for patcher in patches:
        patcher.start()
    try:
        updater = IPUpdater(types.SimpleNamespace(), Queue())
        updater.updated_signal.connect(lambda sender: log.append(["updated"]), weak=False)
        for op in case["ops"]:
            result = None
            try:
                if op[0] == "update":
                    updater.update()
                elif op[0] == "send":
                    updater.send_ip_to_printer(op[1], op[2], op[3])
                elif op[0] == "proper_stop":
                    updater.proper_stop()
                elif op[0] == "additional":
                    updater.update_additional_info(op[1])
                elif op[0] == "quit":
                    updater.quit_evt.set()
            except Exception as exc:  # pylint: disable=broad-except
                result = [type(exc).__name__, str(exc)]
            data = updater.data.dict()
            del data["update_ip_on"]
            steps.append([result, log[:], data, LAN.state.name,
                          updater.first_update])
            log.clear()
    finally:
        for patcher in patches:
            patcher.stop()
        LAN._state = previous
    return steps


print(json.dumps([run_case(case) for case in request["cases"]]))
