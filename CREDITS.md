# Credits

GameDweller is distributed under GPL-3.0. Some of its parts are derived from free software
projects whose logic and data it reuses. Thanks to their authors and contributors.

| Project | License | Reused in GameDweller |
|---|---|---|
| [Prowlarr](https://github.com/Prowlarr/Prowlarr) | GPL-3.0 | `crates/gd-indexers/src/cardigann` (CardigannBase, CardigannParser, CardigannRequestGenerator, CardigannDefinition), Newznab categories, ParseUtil, DateTimeUtil, template tests, escalation of the indexer pauses |
| [Prowlarr Indexers](https://github.com/Prowlarr/Indexers) | see the repository | YAML site definitions, downloaded at runtime from `indexers.prowlarr.com` (not included in the repository) |
| [Cardigann](https://github.com/cardigann/cardigann) | see the repository | Original format of the indexer definitions |
| [cinearr](https://github.com/Garmubu/cinearr) | GPL-3.0 | Go port of the Cardigann engine (HTML parser and CSS selector engine, YAML reader, templates, filters, login, download), definition repository and cache, indexer pauses, the Transmission, Deluge and µTorrent connectors (`crates/gd-clients`), and the user interface patterns of the indexer catalog and of the client settings, the search without accents, the repair of release names, the queue and settings of the integrated client, the cross-seed rules, and the table of the Downloads page with the seeds and peers of each client |
| [Radarr](https://github.com/Radarr/Radarr) | GPL-3.0 | Download client proxies (Transmission, Deluge, µTorrent) at the origin of the cinearr connectors |
| [librqbit](https://github.com/ikatson/rqbit) | Apache-2.0 | The BitTorrent library of the integrated client (`crates/gd-torrent`), and a modified copy of its tracker module (`vendor/librqbit-tracker-comms`, changes listed in its README); its license is installed with GameDweller (`resources/LICENSE-librqbit.txt`) |
| [cross-seed](https://github.com/cross-seed/cross-seed) | Apache-2.0 | The idea of sharing a downloaded release on other trackers (no code reused) |
| [Archivo](https://github.com/Omnibus-Type/Archivo) | OFL-1.1 | Font of the page of the project (`site/assets`), not included in the application |
| [Sandboxie](https://github.com/sandboxie-plus/Sandboxie) | GPL-3.0 | Sandboxie Classic installer bundled with GameDweller for the isolated tests (unmodified) |

Game data: [Steam Store](https://store.steampowered.com) and, optionally, [IGDB](https://www.igdb.com). GameDweller is not endorsed by Valve, Twitch or IGDB.
