> **Wersja 2.0.0** • [Nowe funkcje i uruchomienie](README-2.0.md). Do kompilacji wymagany jest sąsiedni folder pp-core.

# TurboTorrent

Szybki, nowoczesny klient **BitTorrent** dla systemu Windows — napisany w **100% w Rust** (silnik `tokio`/`tt-engine` + natywny interfejs graficzny `egui`/`eframe` + własny instalator SFX). Bez Fluttera, bez Electrona i bez zbędnych zależności DLL.

> **English summary:** 100% pure-Rust Windows BitTorrent client combining a multi-threaded `tokio` engine (`tt-engine`) linked directly into a pure-black `egui`/`eframe` desktop UI (`turbotorrent.exe`), live speed charts, piece availability heatmap, built-in search & RSS, custom SFX installer/uninstaller, and portable launcher.

## Główne funkcje

- **Jedna natywna binarka `turbotorrent.exe`** — silnik `tt-engine` działa bezpośrednio w procesie aplikacji (zero osobnego demona, zero `flutter_windows.dll`).
- **Motyw `#000000` z akcentem `#2F6BFF`** — własny pasek okna (ikona + `TurboTorrent` + aktywna sekcja + `v2.0.0`), czarna ramka DWM, płynna kurtyna startowa oraz dekoracyjne bąbelki w tle.
- **Transfery i szczegóły** — wykres prędkości na żywo, filtry stanu i kategorii, operacje zbiorcze, mapa kawałków (`piece_states`), priorytety plików, kolejka, limity DL/UL/ratio/czasu, przenoszenie danych, lista trackerów i peerów, tworzenie plików `.torrent` oraz przeciąganie `.torrent` na okno.
- **Wyszukiwarka i RSS** — obsługa źródeł (Archive.org, Torznab, RSS, JSON), wykrywanie lokalnych indekserów (Jackett/Prowlarr), import/eksport JSON, kanały RSS i reguły automatycznego pobierania.
- **Diagnostyka i konfiguracja** — test portu, podgląd i eksport logów, DHT/PEX/WebSeeds/UPnP/uTP/LPD/MSE, wybór interfejsu z blokadą VPN (*kill-switch*), harmonogram, filtr IP, kategorie oraz przełącznik języka **Polski / English**.
- **Własny instalator, deinstalator i Portable** (`crates/tt-installer`) — spójne czarne okna SFX z weryfikacją integralności SHA-256.

## Struktura projektu (`crates/`)

1. **`tt-gui`** — natywny interfejs desktopowy (`egui`/`eframe`) kompilowany do `turbotorrent.exe`.
2. **`tt-engine`** — Swarm Manager (Adaptive Pipelining, Rarest-First, Fast Endgame), RSS, wyszukiwarka, konfiguracja, kolejka i diagnostyka.
3. **`tt-bencode`** — zero-copy parser i kanoniczny serializer Bencode.
4. **`tt-proto`** — `.torrent`, `magnet:?`, Peer Wire (BEP 3/6/9/10/11), MSE/PE.
5. **`tt-discovery`** — trackery HTTP/HTTPS/UDP (BEP 15), Kademlia DHT (BEP 5), WebSeed (BEP 19).
6. **`tt-storage`** — zapis wieloplikowy, prealokacja, cache write-back, fast resume i SHA-1.
7. **`tt-installer`** — `tt-packager`, `tt-setup` (instalator + deinstalator) i `tt-portable`.
8. **`tt-daemon`** — opcjonalny headless daemon HTTP/WebSocket dla zaawansowanych zastosowań.

## Wymagania i kompilacja (Windows x64)

Wymagane: [Rust](https://rustup.rs/) (Cargo) oraz Visual Studio Build Tools z Windows SDK (albo MinGW-w64).

```powershell
.\build_all.ps1
```

Gotowe pliki znajdziesz w `target\release\turbotorrent.exe` oraz w `dist\` (`TurboTorrent-Setup-2.0.0.exe`, `TurboTorrent-Portable-2.0.0.exe`).

## Polityka podpisywania kodu (Code Signing Policy)

Aby umożliwić bezpieczną dystrybucję i integrację z **SignPath Foundation**:

- **Źródło wydań:** oficjalne binarki powstają wyłącznie z publicznego kodu w tym repozytorium za pomocą GitHub-hosted runners (`windows-latest`) w workflow `.github/workflows/release.yml`.
- **Publikacja i kontrola zmian:** wydania są wyzwalane wyłącznie z tagów wersji `v*` na gałęzi głównej po przeglądzie kodu.
- **Role:** Autor / Maintainer i Reviewer odpowiadają za kod, weryfikację zmian oraz zatwierdzanie wydań (wymagane MFA na kontach GitHub).
- **Weryfikacja:** do każdego wydania dołączany jest plik `SHA256SUMS.txt`.

## Licencja

Projekt udostępniany jest na licencji **MIT** ([LICENSE](LICENSE)). Wbudowany font Inter podlega licencji SIL Open Font License 1.1 ([fonts/OFL.txt](fonts/OFL.txt)).

## Dodawanie kilku transferów

Przeciągnij kilka plików .torrent na okno lub uruchom program z kilkoma ścieżkami bądź linkami magnet jako osobnymi argumentami. Możesz też na ekranie transferów kliknąć poza polem tekstowym i nacisnąć **Ctrl + V**. Wklej po jednym linku magnet w każdym wierszu. Program pomija niepoprawne wiersze i identyczne wpisy w kolejce.

**Dodaj** zatwierdza bieżący transfer. **Anuluj** pomija pojedynczy wpis. **Esc** w oknie dodawania zamyka je i usuwa pozostałe oczekujące zgłoszenia. Zatwierdzone transfery pozostają bez zmian. Kolejka zgłoszeń działa w pamięci do zamknięcia programu.
