# TurboTorrent 2.0 • skrócona instrukcja

Na Windows x64 uruchom turbotorrent.exe albo instalator. Do pracy na komputerze wystarcza sam program. Panel działa również w wersji desktopowej. Nie uruchamiaj demona i interfejsu graficznego na tym samym katalogu konfiguracji.

## Transfery

- Przeciągnij kilka plików .torrent lub wklej linki magnet po jednym w wierszu na ekranie transferów. Każdy zatwierdzasz oddzielnie. Esc zamyka kolejkę.
- Ustawienia → sekcja przy prealokacji zawiera rezerwę dysku (domyślnie 2048 MiB), folder obserwowany oraz tryb pełnoekranowy. Przy włączonej prealokacji program sprawdza miejsce na pliki całego zestawu pomniejszone o istniejące rozmiary. Dla magnetu pełne rozmiary stają się dostępne po uzyskaniu metadanych. Bez prealokacji pliki rosną przy zapisie, sposób alokacji zależy od systemu plików. Działa bufor zapisu i łączenie operacji. Po zejściu poniżej rezerwy program próbuje wstrzymać pobieranie. Zwolnij miejsce i wznów je ręcznie.
- Obserwowany folder uruchamia automatyczny import bez dodatkowego pytania. Wybierz prywatny katalog. Program czeka na dwie kolejne obserwacje niezmienionego pliku .torrent. Opcjonalne archiwum przetworzone działa dla udanych importów i duplikatów na systemach obsługujących twarde dowiązania. Przy konflikcie nazwy oryginał pozostaje na miejscu.
- Aby przenosić ukończone jednoplikowe torrenty z dostępnymi metadanymi, wpisz np. mp4,mkv i wskaż katalog docelowy. Reguła obowiązuje dla nowych plików .torrent. Dla RSS możesz osobno stosować wyrażenia regularne i kategorie z katalogiem docelowym. Przenoszenie nie scala istniejących plików o tej samej nazwie.
- Opcja pełnego ekranu działa na Windows. Gdy inne aktywne okno zajmuje cały monitor, program stosuje maksymalnie 2048 KiB/s pobierania i 128 KiB/s wysyłania. Niższe limity pozostają aktywne. Funkcja reaguje również na film pełnoekranowy. Nie wykrywa połączeń po RTT.
- Sesje są zapisywane przez plik tymczasowy z poprzednią poprawną wersją w sessions.json.bak. Przy nieczytelnej liście program próbuje odczytać kopię.

## Sieć

Przy wybranym interfejsie silnik sprawdza dostępność co ok. 200 ms, wiąże połączenia z adresem i anuluje zadania peerów, trackerów i WebSeed przy utracie powiązania. Zamyka nasłuch i zatrzymuje usługi DHT/uTP. LPD i mapowanie portów pozostają wyłączone przy wiązaniu z określonym interfejsem. Powrót tego samego adresu pozwala wznowić ruch. Po zmianie adresu VPN może być potrzebny ponowny wybór w ustawieniach. To mechanizm aplikacji. Nie blokuje ruchu innych procesów ani całego DNS systemu. Testy obejmują zniknięcie powiązania w silniku. Szczelność konkretnej konfiguracji Windows i VPN nie została zmierzona.

## Odtwarzanie

Kliknij prawym przyciskiem nazwę transferu i wybierz Otwórz w odtwarzaczu. Program wybiera największy zaznaczony film, włącza tryb sekwencyjny z priorytetem początku i końca, uruchamia VLC albo mpv. Wymagany jest odtwarzacz w PATH lub VLC zainstalowany w Program Files. Dla magnetu zaczekaj na metadane. Lokalny adres jest losowy i służy wyłącznie temu plikowi. Nasłuch przyjmuje nowe połączenia przez maksymalnie 6 godzin. Serwer HTTP obsługuje pojedynczy zakres bajtów i czeka do 60 s na kolejną zweryfikowaną porcję. Dostępność fragmentów i format filmu wpływają na czas rozpoczęcia. Nie udostępniaj adresu odtwarzacza.

## WebUI i API

Najprościej zamknąć program i uruchomić TurboTorrent-WebUI.cmd z rozpakowanego folderu Windows. Skrypt tworzy losowy token na czas sesji i wypisuje go w konsoli. Otwórz http://127.0.0.1:17891 i wklej token. Skrypt przekazuje token aplikacji przez TT_AUTH_TOKEN. Zwykłe uruchomienie bez tej zmiennej nie włącza panelu. Token daje szeroki dostęp administracyjny do API, w tym sterowanie plikami oraz funkcjami zasilania. Przechowuj go prywatnie. Nie wystawiaj portu w Internecie.

Z telefonu korzystaj z przekierowania lokalnego w kliencie SSH na komputer z aktywnym serwerem SSH. Przekieruj lokalny port telefonu 17891 na 127.0.0.1:17891 po stronie komputera. W przeglądarce telefonu otwórz ten sam adres. Na Androidzie z autoryzowanym USB alternatywą jest polecenie adb reverse tcp:17891 tcp:17891. Po użyciu wykonaj adb reverse --remove tcp:17891.

Tryb samodzielny bez aplikacji desktopowej

```powershell
.\tt-daemon.exe --port 17891 --config-dir .\dane-daemona
```

Jeśli nie podano tokenu i nie ma go w konfiguracji, demon wypisze TOKEN i READY_PORT. Na Linuxie w katalogu turbotorrent-github wykonaj cargo build --locked --release -p tt-daemon i uruchom target/release/tt-daemon z tymi samymi argumentami. Wymagany jest sąsiedni pp-core.

Panel i GET /api/health są publiczne na adresie lokalnym. Dane transferów, polecenia REST, WebSocket /api/ws i GET /stream/{id}/{indeks} wymagają nagłówka Authorization z wartością Bearer i tokenem. Nie umieszczaj tokenu w URL. Odczyt listy w PowerShell

```powershell
$h = @{Authorization = "Bearer $env:TT_AUTH_TOKEN"}
Invoke-RestMethod http://127.0.0.1:17891/api/torrents -Headers $h
```

Do budowy aplikacji uruchom build_all.ps1. Informacje o podpisach aktualizacji zawiera README wspólnego pp-core.
