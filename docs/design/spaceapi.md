# SpaceAPI

A space's status as SpaceAPI JSON, so SpaceAPI apps, bots and the directory read a Maker Connect space
(#333; research #332).

## The reference

SpaceAPI schema v15: `SpaceApi/schema` `15.json` at `f62c6cf` (2025-08-07). Our output validates
against that file in a test.

## The endpoint

`GET /spaces/{uid}/spaceapi.json`: no login, `application/json`, `Access-Control-Allow-Origin: *`.
Per space a switch *Publish SpaceAPI* in its settings; off: 404.

## The JSON

| Field | From |
|---|---|
| `api_compatibility` | `["15"]` |
| `space` | the space's name |
| `logo`, `url` | the space's settings |
| `contact` | the space's settings (email, phone, matrix, mastodon, ml, irc, …) |
| `location` | the space's settings (address, lat, lon, country_code); `timezone` = `spaces.time_zone` |
| `state.open`, `state.lastchange` | an *Open* / *Closed* switch for the space in the hub |
| `sensors.*` | what the space's devices measure, as each sensor arrives (door controller, sensor node, Shelly) |

## Steps

- #335: the settings, the switch, the endpoint; the test against `15.json`.
- #336: open/closed in the hub and on an e-paper tag; tried with a SpaceAPI client; in the directory.
