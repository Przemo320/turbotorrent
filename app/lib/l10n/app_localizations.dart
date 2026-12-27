import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

class AppLocalizations {
  final Locale locale;

  const AppLocalizations(this.locale);

  bool get isEn => locale.languageCode.toLowerCase() == 'en';

  static const List<Locale> supportedLocales = [
    Locale('pl'),
    Locale('en'),
  ];

  static const LocalizationsDelegate<AppLocalizations> delegate =
      _AppLocalizationsDelegate();

  static AppLocalizations of(BuildContext context) {
    return Localizations.of<AppLocalizations>(context, AppLocalizations) ??
        const AppLocalizations(Locale('pl'));
  }

  String tr(String pl, String en) => isEn ? en : pl;

  String get appTitle => 'TurboTorrent';
  String get searchHint => tr('Szukaj torrenta...', 'Search torrent...');
  String get speedFull => tr('Pełna prędkość', 'Full speed');
  String get speedEco => tr('Oszczędzanie łącza', 'Bandwidth saver');
  String get filterAll => tr('Wszystkie', 'All');
  String get filterDownloading => tr('Pobierane', 'Downloading');
  String get filterCompleted => tr('Ukończone', 'Completed');
  String get filterPaused => tr('Wstrzymane', 'Paused');
  String get filterQueued => tr('W kolejce', 'Queued');
  String get emptyTorrentsTitle =>
      tr('Brak dodanych torrentów', 'No torrents added');
  String get emptyTorrentsSubtitle => tr(
        'Kliknij + albo przeciągnij plik .torrent lub link magnet na okno.',
        'Click + or drop a .torrent file or magnet link onto the window.',
      );
  String get settings => tr('Ustawienia', 'Settings');
  String get rssTitle => tr('Kanały RSS i reguły', 'RSS Feeds & Rules');
  String get diagnosticsTitle => tr('Diagnostyka', 'Diagnostics');
  String get createTorrentTitle =>
      tr('Utwórz plik .torrent', 'Create .torrent file');
  String get addTorrentTitle => tr('Dodaj torrent', 'Add torrent');
  String get addTorrentTooltip => addTorrentTitle;
  String get limitsSectionTitle =>
      tr('Limity połączeń i prędkości', 'Connection and speed limits');
  String get autoPublicTrackers =>
      tr('Automatyczne publiczne trackery', 'Automatic public trackers');
  String get retry => tr('Spróbuj ponownie', 'Retry');
  String get forceRecheck => tr('Sprawdź pliki ponownie', 'Force recheck');
  String get moveStorage => tr('Przenieś dane', 'Move data');
  String get prioritySkip => tr('Pomiń', 'Skip');
  String get priorityNormal => tr('Normalny', 'Normal');
  String get priorityHigh => tr('Wysoki', 'High');
  String get tabOverview => tr('Podsumowanie', 'Overview');
  String get tabFiles => tr('Pliki', 'Files');
  String get tabQueueLimits => tr('Kolejka i limity', 'Queue & Limits');
  String get tabTrackersPeers => tr('Trackery i peerzy', 'Trackers & Peers');
  String get languageLabel => tr('Język interfejsu', 'Interface language');
  String get noCategory => tr('Bez kategorii', 'Uncategorized');
  String get searchTorrentsTitle =>
      tr('Wyszukiwarka torrentów', 'Torrent search');
  String get searchSourcesBtn =>
      tr('Źródła wyszukiwania', 'Search sources');
  String get schedulerTitle => tr('Harmonogram prędkości', 'Speed scheduler');
  String get ipFilterTitle => tr('Filtr IP', 'IP Filter');
  String get incompleteDirLabel =>
      tr('Folder tymczasowy (pobierane)', 'Temporary folder (incomplete)');
  String get autostartWindows =>
      tr('Uruchamiaj z systemem Windows', 'Start with Windows');
  String get onCompleteActionLabel =>
      tr('Po zakończeniu wszystkich pobierań', 'When all downloads finish');
  String get openFolderExplorer =>
      tr('Otwórz folder w Eksploratorze', 'Open folder in Explorer');
  String get detectIndexersBtn =>
      tr('Wykryj Jackett / Prowlarr', 'Detect Jackett / Prowlarr');
  String get importJsonBtn => tr('Importuj JSON', 'Import JSON');
  String get exportJsonBtn => tr('Eksportuj JSON', 'Export JSON');

  String statusLabel(String state) {
    switch (state.toLowerCase()) {
      case 'downloading':
        return tr('Pobieranie', 'Downloading');
      case 'seeding':
        return tr('Udostępnianie', 'Seeding');
      case 'queued':
        return tr('W kolejce', 'Queued');
      case 'paused':
        return tr('Wstrzymany', 'Paused');
      case 'checking':
        return tr('Sprawdzanie', 'Checking');
      case 'fetching_metadata':
      case 'metadata':
        return tr('Metadane', 'Metadata');
      case 'error':
        return tr('Błąd', 'Error');
      default:
        return state;
    }
  }
}

class _AppLocalizationsDelegate
    extends LocalizationsDelegate<AppLocalizations> {
  const _AppLocalizationsDelegate();

  @override
  bool isSupported(Locale locale) =>
      locale.languageCode == 'pl' || locale.languageCode == 'en';

  @override
  Future<AppLocalizations> load(Locale locale) {
    return SynchronousFuture<AppLocalizations>(AppLocalizations(locale));
  }

  @override
  bool shouldReload(_AppLocalizationsDelegate old) => false;
}
