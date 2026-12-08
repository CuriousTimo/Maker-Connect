# Cameras

Cameras in general, nothing model-specific in code (owner, 2026-11-16; [archive/plans/cameras.md](../archive/plans/cameras.md)).
A camera is a device of kind `camera`, linked to a machine or a room; it is never a machine in the
machine list (#5). The hub on a Pi decodes and transcodes nothing.

## Two sources, one module

| Source | Path | References | Where |
|---|---|---|---|
| Network camera (`rtsp`) | camera → hub over RTSP/TCP → browser over WebSocket (fMP4, MSE) | retina 0.4.22 `2b6b7fe` (RTSP side); go2rtc v1.10.0 `e220416` (muxer, `internal/mp4/ws.go`, `www/video-rtc.js`) | hub's LAN only |
| USB webcam (`agent`) | camera → agent (nokhwa capture, MJPEG passed through) → hub → browser | nokhwa 0.10.11 (owner's exception, "nokhwa overal"); missing Huffman tables added by FFmpeg's bitstream filter `libavcodec/bsf/mjpeg2jpeg.c` with the tables of `libavcodec/jpegtabs.h` (= T.81 annex K.3), FFmpeg master `f1d4dd2b`, LGPL-2.1-or-later | any agent host (Linux, Windows, macOS) |

```mermaid
flowchart LR
  rtspcam["RTSP camera"]
  usbcam["USB webcam, UVC MJPEG"]
  agent["Agent: nokhwa capture, mjpeg2jpeg adds DHT"]
  hub["Hub module cameras: one session per camera, GOP since last key frame"]
  browser["Browser: go2rtc player, MSE or mjpeg"]
  rtspcam -->|"RTSP over TCP, retina"| hub
  usbcam --> agent
  agent -->|"snapshots PUT /c/snapshot"| hub
  hub -->|"live: GET the agent's MJPEG stream, only while watched"| agent
  hub -->|"WebSocket: init, fragments (RTSP); JPEG frames (USB)"| browser
```

### Why FFmpeg's filter, not PrusaLink

A UVC camera's MJPEG frame has no Huffman tables (DHT), so Safari and macOS ImageIO show nothing (seen
on the Logitech C270). The agent adds them as FFmpeg's `mjpeg2jpeg` bitstream filter does
(`crates/agent/src/camera.rs:1-9`, `89a8c4e`). PrusaLink meets the same problem and its fix is an
unmerged pull request (prusa3d/Prusa-Link#1062); an unmerged PR is not a reference, and PrusaLink is
not used for cameras at all (owner, 2026-11-16)
([decision](decisions/20261119-usb-camera-dht-ffmpeg.md)).

## Viewing and rights

- The browser side is go2rtc's: the viewer's first text message names its codecs, the answer
  `{"type":"mse","value":"video/mp4; codecs=…"}`, then binary init and fragments; errors as
  `{"type":"error","value":"mse: …"}`; 5 s write deadline; no pings; a viewer that falls behind loses
  frames.
- Ours (owner, 2026-11-16): a new viewer first gets the frames since the last key frame, so the
  picture comes at once. Memory: one GOP per camera, not bounded for a camera that never sends another
  key frame ([risks](risks-and-open.md#risks)).
- **Who may view:** a machine camera, whoever may view the machine (`device.view`, guests too); a room
  camera, a minimum role per camera, default admin. How the room role fits the action model is
  [OQ-17](risks-and-open.md#oq-17-room-camera-rights-in-the-action-model).
- Adding, changing and removing cameras: admins, on the Cameras tab of Space, in the audit log; the
  password never comes back in a page and is never logged.
- A network camera's session runs only while someone watches (#138), as go2rtc v1.10.0's streams
  (`internal/streams`: the first viewer's `AddConsumer` dials and starts it and waits for the open; the
  last viewer's `RemoveConsumer` stops it at once, its reconnecting too). A failed open is that viewer's
  error (`mse: streams: …`); the next viewer opens again. Saving or removing a camera ends its sessions.
- A camera may have a sub stream, a second address with a session of its own (#136); ours: the machine
  page's small Now preview reads it, every other view the main address.
- Ours (UI): each player shows its session's status live, by SSE from `/cameras/{id}/status`.
- Measured 2026-12-08 (ONVIF `GetDeviceInformation`, `GetStreamUri`): LSC Mini 16S, firmware
  `ppstrong-a3-tuya2_lsc-4.0.6.20210311` (192.168.60.72), and LSC Bell 8T, the newer
  `ppstrong-c71-tuya2_lsc-5.0.6.20210331` (192.168.60.71), give the same: profiles `IPCProfilesToken0`
  and `1`, `rtsp://IP:8554/Streaming/Channels/101` (1920x1080 H.264 Main) and `/102` (640x360). Both
  play through the hub, main and sub at once, also as `onvif://IP:8000` and `?subtype=1`.

## USB cameras: snapshots, then live view

Owner, 2026-11-20: "eerst wat prusa heeft. daarna de live stream . alleen als iemand kijkt"; "in de
camera settings een keuze tussen prusa mode / live" ([OQ-9](risks-and-open.md#oq-9-how-usb-camera-video-reaches-the-hub)).

1. **Snapshots** go by the SDK's own camera protocol, unchanged: `POST /p/camera`, then `PUT /c/snapshot`
   with `Fingerprint` and `Token`, at the SDK's trigger schemes
   ([prusa-sdk-extension.md](prusa-sdk-extension.md#part-5-a-usb-camera)).
2. **Live view** as Prusa Connect Local's generic camera, "read only while somebody watches"
   (`reference/prusa-connect` `2e8c62b` `adapters/camera/generic/generic.go:37`; owner 2026-11-23,
   [decision](decisions/20261123-usb-camera-live-view-pulled.md)). The agent serves each camera's MJPEG
   stream, in the format of Prusa's ESP32-CAM firmware, and names its address `stream_url` in
   the camera's registration ([part 5](prusa-sdk-extension.md#part-5-a-usb-camera)). The hub reads it from
   the first viewer to the last and hands the frames to the browser in go2rtc's WebSocket `mjpeg` mode
   (go2rtc v1.10.0 `internal/mjpeg/mjpeg.go:225-248`, `www/video-rtc.js:395-403`, `:618-624`), on the same
   player and `/api/v1/cameras/{id}/ws` as a network camera. Nothing is decoded or re-encoded. Not through
   the agent's own WireGuard (onetun forwards outwards only): there a camera has snapshots only.
3. **One capture per camera** feeds both the stream and the snapshots (a USB camera opens once).
4. **Set up in the hub, not on the agent** (owner, 2026-11-23: "een camera is een camera. dus we doen het
   niet anders dan de rtsp/onvif"): the agent registers each camera the SDK's auto-detect finds
   (`camera_configurator.py`); it shows up in Space → Cameras, where it is named and linked to a machine or
   a room. The agent has no camera page.
5. **Per camera:** snapshots only, or snapshots plus live view (with or without `stream_url`).

## Not in this design yet

A USB camera's identity across replugs ([OQ-15](risks-and-open.md#oq-15-device-identity-across-replugs-and-agents)),
ONVIF discovery, never reading a camera-given address that points elsewhere (proposed; go2rtc's
`pkg/onvif/client.go` `GetURI` uses the answer as it is), the USB camera's live view (#96),
HTTPS, per-layer snapshots, privacy (who may watch, logging, notices; the microphone is never opened),
WebRTC on a fat hub, cameras outside the hub's LAN.
