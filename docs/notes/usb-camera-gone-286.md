# #286: a USB camera that disappears, as the SDK and PrusaLink handle it

**Read:** `reference/Prusa-Connect-SDK-Printer` checked out at `dea3ad5874f1b590cbe9652379b79662ffc03de4`
(the pin is being moved from `db8bb12`; the camera lines quoted below are the ones our port at `db8bb12`
has, and `tests/camera_reference.rs` still passes against this checkout); `reference/Prusa-Link` at
`3eb19177913806687638d591f4bde65f772a07ab`; `reference/prusa-connect` (Connect Local, clean room) at
`2e8c62bdcac91bdf610aa16d753c385bfb536caa`.

## 1. A photo fails: the camera is disconnected and dropped

SDK `camera_driver.py:238-248`, `_photo_taker`: "If a camera errors out while taking a photo it's
considered disconnected" … `log.exception(` "The driver %s broke while taking a photo. " "Disconnecting",
`self.name)` then `self.disconnect()`.

SDK `camera_driver.py:182-195`, `disconnect`: "Called when a camera breaks down or disconnects. Does not
raise" … `self._disconnect()`; `if self._connected:` … `self._connected = False` and
`self.disconnected_cb(self)`.

SDK `camera_configurator.py:222-224`, the callback: "This camera is defunct, remove it from SDK cameras",
`self.camera_controller.remove_camera(loaded_driver.camera_id)`. `camera_controller.py:68-75`: "Removes
the camera, either on request, or because it became disconnected": out of its trigger pile and
`_cameras`, so no photo is taken or sent any more.

A connect that fails does the same through `disconnect` (`camera_driver.py:77-82`): `log.exception(`
"Initialization of camera %s has failed" …`)`.

A photo that never returns: `camera_controller.py:85-97`, `disconnect_stuck_cameras`, "Calls disconnect on
any cameras deemed stuck by being busy for longer than Camera.busy_timeout" (`CAMERA_BUSY_TIMEOUT = 20`,
`const.py:15`), `log.warning(` "Camera: %s id: %s looks stuck. Disconnecting" `…)`.

The SDK tells the server nothing when a camera is dropped: the server sees only that no snapshot comes.

**Ours:** ported as it is (`crates/connect-sdk/src/camera_driver.rs` `photo_taker`, `disconnect`;
`camera_configurator.rs` `load_driver`'s callback; `camera_controller.rs` `remove_camera`,
`disconnect_stuck_cameras`). The nokhwa driver's `take_a_photo` returns the capture thread's error (a
gone device's `VIDIOC_DQBUF` fails) or `TimeoutError` after `CAMERA_WAIT_TIMEOUT`, so it goes down this path.

## 2. The camera comes back: the governor connects it again

PrusaLink `camera_governor.py:29-35`, `_govern`: "Monitors the cameras re-starts failed ones, optionally
scans for newly connected ones": `disconnect_stuck_cameras()` then `self.camera_configurator.load_cameras()`,
every `CAMERA_SCAN_INTERVAL = 30` (`const.py:104`).

SDK `camera_configurator.py:241-248`, `_filter_new_configs`: "Only allow configs for unknown or broken
cameras" (`if not self.is_connected(camera_id)`). `:250-270`, `_get_updated_configs`: "If we detect a camera
with the same ID we update its config, for example path, to reflect this change". `:330-352`,
`_load_driver`: `loaded_driver.connect()`, and `if loaded_driver.is_connected:` the camera goes back into
the controller and "Take the first photo right away".

So a camera that comes back under the same id (its serial, #223) is opened again by itself within one
scan interval; no restart. **Ours:** `crates/agent/src/cameras.rs` `govern` does this.

## 3. How it is shown

PrusaLink `web/cameras.py:95-129`, `list_cameras`: "List cameras in order, with disconnected cameras at
the bottom", each with `"connected"` (`camera_configurator.is_connected`) and `"detected"`
(`camera_id in camera_configurator.detected`). **Ours:** the agent's Cameras tab lists the loaded
cameras with these two.

The hub's side of a pushed camera: Connect Local's push camera (`adapters/camera/push/push.go:28-31`):
"defaultStale is how long a pushed frame is served after it arrived. After that the camera reports no
frame, so a camera that stopped sending does not show its last picture forever." `defaultStale = 5 *
time.Minute`. **Ours (UI):** past those 5 minutes an agent camera's pages say "No new picture since
HH:MM" above its last still (the owner's issue text), where Connect Local shows no picture.

## Not covered / open

- What happened on .67 on 2026-11-27: the agent's journal of that day is gone (it starts 2026-11-30),
  so why it logged nothing is not known. Paths 1 and 2 log on every way down.
- nokhwa 0.10.11 polls the device with no timeout (`v4l` 0.14 `MmapStream::dequeue`, `timeout` `None`
  → `poll(..., -1)`). A device that neither errors nor gives frames keeps the capture thread there; the
  photo still fails after `CAMERA_WAIT_TIMEOUT`, but `Capture::stop` waits for that thread. PrusaLink's
  V4L2 driver has no thread (`select` with `CAMERA_WAIT_TIMEOUT` per frame, `v4l2_driver.py:410-423`).
  Not changed here.
