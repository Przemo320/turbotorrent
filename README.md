# TurboTorrent

Szybki, nowoczesny klient **BitTorrent** dla systemu Windows zbudowany w architekturze dwuwarstwowej (**Rust + Flutter Desktop**).

> **English summary:** Fast, modern Windows BitTorrent client combining a multi-threaded Rust engine daemon (`tt-daemon.exe`) with a pure-black Flutter desktop UI, live telemetry charts, custom SFX installer/uninstaller, and portable launcher.

## Architektura

- **`engine/` (Rust Cargo Workspace):** natywny silnik BitTorrent (`tt-daemon.exe`) z lokalnym API HTTP oraz strumieniem telemetrii WebSocket na `127.0.0.1` (`axum`).
- **`app/` (Flutter Desktop Windows):** lekki interfejs na czysto czarnym tle `#000000` z własnym paskiem tytułu (ikona + nazwa + sekcja + wersja), płynną kurtyną startową `SplashCurtain`, bąblami tła i wykresami prędkości `fl_chart`.
- **`engine/crates/tt-installer/`:** własny instalator, deinstalator i wersja Portable (`.exe` SFX z SHA-256 i dopasowaną czarną oprawą okna).

### Moduły silnika (`engine/crates/`)

1. **`tt-bencode`** — parser i serializer Bencode zachowujący dokładne bajty słownika `info` dla `info_hash` (SHA-1).
2. **`tt-proto`** — obsługa `.torrent` i `magnet:?`, Peer Wire (BEP 3), Fast Extension (BEP 6), Extension Protocol (BEP 10), `ut_metadata` (BEP 9) oraz `ut_pex` (BEP 11).
3. **`tt-discovery`** — trackery HTTP/HTTPS i UDP (BEP 15), Kademlia DHT (BEP 5) oraz WebSeed (BEP 19).
4. **`tt-storage`** — zapis wieloplikowy, pre-alokacja, cache write-back w RAM, *fast resume* oraz równoległa weryfikacja SHA-1.
5. **`tt-engine`** — Swarm Manager z **Adaptive Pipelining (8 → 250 bloków 16 KiB)**, **Rarest-First**, **Fast Endgame**, wykrywaniem wolnych/zawieszonych peerów i seedingiem *tit-for-tat*.
6. **`tt-daemon`** — usługa uruchamiana w tle przez aplikację GUI (flaga `--port 0`, `READY_PORT:<port>`).
7. **`tt-installer`** — instalator `TurboTorrent-Setup.exe`, deinstalator `Uninstall.exe` i wersja `TurboTorrent-Portable.exe`.

## Wymagania i kompilacja (Windows x64)

Wymagane: [Rust](https://rustup.rs/), [Flutter SDK](https://docs.flutter.dev/get-started/install/windows/desktop) (`stable`, `3.50+`) oraz Visual Studio Build Tools z Windows SDK (C++ Desktop).

```powershell
.\build_all.ps1
```

Skrypt uruchamia `cargo clippy`, testy Rust, kompilację `tt-daemon.exe`, `flutter analyze`, `flutter test`, kompilację `flutter build windows --release` oraz pakowanie instalatora i wersji Portable do folderu `dist\`.

Opcjonalnie można przekazać certyfikat do podpisania binarek przez `sign_release.ps1` (zmienne środowiskowe `TURBOTORRENT_CERT_PATH`, `TURBOTORRENT_CERT_PASSWORD` lub `TURBOTORRENT_CERT_THUMBPRINT`).

## Polityka podpisywania kodu (Code Signing Policy)

Aby umożliwić bezpieczną dystrybucję i integrację z **SignPath Foundation**:

- **Źródło wydań:** oficjalne binarki powstają wyłącznie z publicznego kodu w tym repozytorium za pomocą GitHub-hosted runners (`windows-latest`) w workflow `.github/workflows/release.yml`.
- **Publikacja i kontrola zmian:** wydania tworzone są wyłącznie z tagów wersji `v*` na gałęzi głównej po przeglądzie kodu.
- **Role:** Autor / Maintainer i Reviewer odpowiadają za kod, weryfikację zmian oraz zatwierdzanie wydań (wymagane MFA na kontach GitHub).
- **Weryfikacja:** do każdego wydania dołączany jest plik `SHA256SUMS.txt`.

## Licencja

Kod silnika i projektu udostępniany jest na licencji **MIT** ([LICENSE](LICENSE)). Zależności Rust i Dart/Flutter zachowują własne licencje open-source.
