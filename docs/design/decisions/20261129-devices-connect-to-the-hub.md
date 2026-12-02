# Devices connect to the hub; the hub does not connect to devices

Date: 2026-11-29  
Status: accepted  
Decided by: owner, 2026-11-29: "altijd via een agent omdat het dan van de agent naar de hub is. niet van de hub naar een device." — "de enige uitzondering die we tot nu toe hierop hebben is onvif toch?"

## Decision

- A device reaches the hub; the hub opens no connection to a device. A device that cannot connect to the hub itself goes through an agent, which connects to the hub ([the agent link](20261120-agent-link-is-prusa-connect-protocol.md)).
- This holds whatever the device's own transport is. The Riden RD6006 goes through an agent over USB (Modbus RTU) and also later over its Wi-Fi dongle with the Modbus firmware (Modbus TCP): one driver, in the agent; only the transport differs ([drivers.md](../../rules/drivers.md)).
- An agent may reach its device over the LAN when the device is only a server: the MegaCell charger
  (megacnc `1d4ea31`) answers HTTP and connects to nothing, so an agent polls it and connects to the hub
  (owner, 2026-11-29: "4 ok"). The hub still opens no connection to it.
- **The one exception so far: network cameras.** The hub finds them over ONVIF and pulls their picture over RTSP (L12, `crates/hub/src/cameras.rs`).

## What already follows it

Prusa printers (Buddy) connect to the hub's `/p/ws` (L11); agents connect to `/p/register` and `/p/ws`; the parked Klipper route gives Moonraker a token to connect with. The hub's other outbound connections reach no device: the release host and the OpenPrintTag database (L16, L17).
