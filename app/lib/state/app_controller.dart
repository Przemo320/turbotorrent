import 'dart:async';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:window_manager/window_manager.dart';

import '../daemon_manager.dart';
import '../l10n/app_localizations.dart';
import '../models.dart';

enum AppScreen { list, search, rss, diagnostics, settings }

enum TorrentFilter { all, downloading, completed, paused, queued }

enum TorrentSortMode { queue, recent, name, progress, speed }

class AppController extends ChangeNotifier {
  final bool enableDaemon;
  final DaemonManager daemon;

  AppController({
    this.enableDaemon = true,
    DaemonManager? daemonOverride,
  }) : daemon = daemonOverride ?? DaemonManager.instance;

  Locale _locale = const Locale('pl');
  AppScreen _screen = AppScreen.list;
  TorrentFilter _filter = TorrentFilter.all;
  TorrentSortMode _sortMode = TorrentSortMode.queue;
  String _searchQuery = '';
  String? _categoryFilter;
  String? _tagFilter;

  bool _daemonConnected = false;
  String? _daemonError;
  bool _ecoMode = false;
  bool _minimizeToTray = false;
  bool _notifyOnComplete = true;
  bool _notifyOnError = true;
  bool _notifyOnRss = true;

  List<TorrentSummary> _torrents = const [];
  final Map<String, TorrentSummary> _prevSummaries = {};
  final Set<String> _seenRssNotifyIds = {};
  final Set<String> _favorites = {};
  final Set<String> _selectedIds = {};
  String? _lastClickedId;
  String? _selectedDetailId;
  TorrentDetails? _selectedDetails;

  EngineConfig? _config;
  List<CategoryConfig> _categories = const [];
  RssState _rssState = const RssState();
  List<LogEntry> _logs = const [];
  List<NetworkInterfaceInfo> _interfaces = const [];
  PortCheckResult? _portCheckResult;
  bool _portChecking = false;
  UpdateCheckResult? _updateResult;
  bool _checkingUpdate = false;
  bool _autostartEnabled = false;

  List<SearchProvider> _searchProviders = const [];
  List<SearchResultItem> _searchResults = const [];
  List<SearchProviderError> _searchErrors = const [];
  bool _searching = false;
  int _lastSearchMs = 0;
  String? _searchErrorText;

  int _prevActiveDownloadsCount = 0;
  int? _postCompleteCountdownSeconds;
  String? _pendingPowerAction;
  Timer? _countdownTimer;

  int _globalDlBps = 0;
  int _globalUlBps = 0;
  int _globalPeakDlBps = 0;
  int _dhtNodes = 0;
  int _listenPort = 51413;
  String _natStatus = '';
  bool _killswitchActive = false;
  String? _boundInterfaceIp;
  int _totalInFlight = 0;
  int _totalDiskQueue = 0;

  StreamSubscription<WsSnapshot>? _wsSub;
  StreamSubscription<String>? _daemonExitSub;
  Timer? _detailsTimer;
  Timer? _logsTimer;
  bool _disposed = false;

  Locale get locale => _locale;
  AppLocalizations get l10n => AppLocalizations(_locale);
  AppScreen get screen => _screen;
  TorrentFilter get filter => _filter;
  TorrentSortMode get sortMode => _sortMode;
  String get searchQuery => _searchQuery;
  String? get categoryFilter => _categoryFilter;
  String? get tagFilter => _tagFilter;

  bool get daemonConnected => _daemonConnected;
  String? get daemonError => _daemonError;
  bool get ecoMode => _ecoMode;
  bool get minimizeToTray => _minimizeToTray;
  bool get notifyOnComplete => _notifyOnComplete;
  bool get notifyOnError => _notifyOnError;
  bool get notifyOnRss => _notifyOnRss;

  List<TorrentSummary> get torrents => _torrents;
  Set<String> get favorites => _favorites;
  Set<String> get selectedIds => _selectedIds;
  String? get selectedDetailId => _selectedDetailId;
  TorrentDetails? get selectedDetails => _selectedDetails;

  TorrentSummary? get selectedSummary {
    if (_selectedDetailId == null) return null;
    for (final t in _torrents) {
      if (t.id == _selectedDetailId) return t;
    }
    return null;
  }

  EngineConfig? get config => _config;
  List<CategoryConfig> get categories => _categories;
  RssState get rssState => _rssState;
  List<LogEntry> get logs => _logs;
  List<NetworkInterfaceInfo> get interfaces => _interfaces;
  PortCheckResult? get portCheckResult => _portCheckResult;
  bool get portChecking => _portChecking;
  UpdateCheckResult? get updateResult => _updateResult;
  bool get checkingUpdate => _checkingUpdate;
  bool get autostartEnabled => _autostartEnabled;

  List<SearchProvider> get searchProviders => _searchProviders;
  List<SearchResultItem> get searchResults => _searchResults;
  List<SearchProviderError> get searchErrors => _searchErrors;
  bool get searching => _searching;
  int get lastSearchMs => _lastSearchMs;
  String? get searchErrorText => _searchErrorText;
  int? get postCompleteCountdownSeconds => _postCompleteCountdownSeconds;
  String? get pendingPowerAction => _pendingPowerAction;

  int get globalDlBps => _globalDlBps;
  int get globalUlBps => _globalUlBps;
  int get globalPeakDlBps => _globalPeakDlBps;
  int get dhtNodes => _dhtNodes;
  int get listenPort => _listenPort;
  String get natStatus => _natStatus;
  bool get killswitchActive => _killswitchActive;
  String? get boundInterfaceIp => _boundInterfaceIp;
  int get totalInFlight => _totalInFlight;
  int get totalDiskQueue => _totalDiskQueue;

  List<String> get allTags {
    final s = <String>{};
    for (final t in _torrents) {
      s.addAll(t.tags);
    }
    final list = s.toList()..sort();
    return list;
  }

  List<TorrentSummary> get visibleTorrents {
    final q = _searchQuery.trim().toLowerCase();
    final filtered = _torrents.where((t) {
      if (q.isNotEmpty) {
        final inName = t.name.toLowerCase().contains(q);
        final inCat = t.category.toLowerCase().contains(q);
        final inTags = t.tags.any((tag) => tag.toLowerCase().contains(q));
        if (!inName && !inCat && !inTags) return false;
      }
      if (_categoryFilter != null && _categoryFilter!.isNotEmpty) {
        if (t.category != _categoryFilter) return false;
      }
      if (_tagFilter != null && _tagFilter!.isNotEmpty) {
        if (!t.tags.contains(_tagFilter)) return false;
      }
      switch (_filter) {
        case TorrentFilter.all:
          return true;
        case TorrentFilter.downloading:
          return t.isActiveDownload;
        case TorrentFilter.completed:
          return t.isCompleted;
        case TorrentFilter.paused:
          return t.isPaused || t.isError;
        case TorrentFilter.queued:
          return t.isQueued;
      }
    }).toList();

    filtered.sort((a, b) {
      final aFav = _favorites.contains(a.id) ? 0 : 1;
      final bFav = _favorites.contains(b.id) ? 0 : 1;
      if (_sortMode != TorrentSortMode.queue && aFav != bFav) {
        return aFav.compareTo(bFav);
      }
      switch (_sortMode) {
        case TorrentSortMode.queue:
          return a.queuePosition.compareTo(b.queuePosition);
        case TorrentSortMode.recent:
          return b.addedAtUnix.compareTo(a.addedAtUnix);
        case TorrentSortMode.name:
          return a.name.toLowerCase().compareTo(b.name.toLowerCase());
        case TorrentSortMode.progress:
          return b.progress.compareTo(a.progress);
        case TorrentSortMode.speed:
          return b.downloadBps.compareTo(a.downloadBps);
      }
    });
    return filtered;
  }

  Future<void> initialize() async {
    await _loadPrefs();
    if (enableDaemon) {
      await _attachDaemon();
    }
  }

  Future<void> _loadPrefs() async {
    try {
      final prefs = await SharedPreferences.getInstance();
      final lang = prefs.getString('app_locale') ?? 'pl';
      _locale = Locale(lang == 'en' ? 'en' : 'pl');
      _minimizeToTray = prefs.getBool('minimize_to_tray') ?? false;
      _notifyOnComplete = prefs.getBool('notify_on_complete') ?? true;
      _notifyOnError = prefs.getBool('notify_on_error') ?? true;
      _notifyOnRss = prefs.getBool('notify_on_rss') ?? true;
      _favorites
        ..clear()
        ..addAll(prefs.getStringList('favorite_torrents') ?? const []);
      final tok = prefs.getString('api_auth_token') ?? '';
      if (tok.isNotEmpty) {
        daemon.setAuthToken(tok);
      }
      if (Platform.isWindows && enableDaemon) {
        await windowManager.setLocale(_locale.languageCode);
        await windowManager.setMinimizeToTray(_minimizeToTray);
        _autostartEnabled = await windowManager.getAutostart();
      }
      _notify();
    } catch (_) {}
  }

  Future<void> setLocale(String languageCode) async {
    _locale = Locale(languageCode == 'en' ? 'en' : 'pl');
    _notify();
    try {
      if (Platform.isWindows && enableDaemon) {
        await windowManager.setLocale(_locale.languageCode);
      }
      final prefs = await SharedPreferences.getInstance();
      await prefs.setString('app_locale', _locale.languageCode);
    } catch (_) {}
  }

  Future<void> setMinimizeToTray(bool value) async {
    _minimizeToTray = value;
    _notify();
    try {
      final prefs = await SharedPreferences.getInstance();
      await prefs.setBool('minimize_to_tray', value);
      if (Platform.isWindows) {
        await windowManager.setMinimizeToTray(value);
      }
    } catch (_) {}
  }

  Future<void> setNotificationPrefs({
    bool? onComplete,
    bool? onError,
    bool? onRss,
  }) async {
    if (onComplete != null) _notifyOnComplete = onComplete;
    if (onError != null) _notifyOnError = onError;
    if (onRss != null) _notifyOnRss = onRss;
    _notify();
    try {
      final prefs = await SharedPreferences.getInstance();
      await prefs.setBool('notify_on_complete', _notifyOnComplete);
      await prefs.setBool('notify_on_error', _notifyOnError);
      await prefs.setBool('notify_on_rss', _notifyOnRss);
    } catch (_) {}
  }

  void setScreen(AppScreen s) {
    _screen = s;
    _logsTimer?.cancel();
    if (s == AppScreen.search && enableDaemon) {
      loadSearchProviders();
      loadCategories();
    } else if (s == AppScreen.rss && enableDaemon) {
      refreshRssData();
    } else if (s == AppScreen.diagnostics && enableDaemon) {
      loadLogs();
      loadInterfaces();
      _logsTimer = Timer.periodic(
        const Duration(seconds: 2),
        (_) => loadLogs(),
      );
    } else if (s == AppScreen.settings && enableDaemon) {
      loadConfig();
      loadCategories();
      loadInterfaces();
      loadAutostart();
    }
    _notify();
  }

  void setFilter(TorrentFilter f) {
    _filter = f;
    _notify();
  }

  void setSortMode(TorrentSortMode mode) {
    _sortMode = mode;
    _notify();
  }

  void setSearchQuery(String q) {
    _searchQuery = q;
    _notify();
  }

  void setCategoryFilter(String? cat) {
    _categoryFilter = (_categoryFilter == cat) ? null : cat;
    _notify();
  }

  void setTagFilter(String? tag) {
    _tagFilter = (_tagFilter == tag) ? null : tag;
    _notify();
  }

  Future<void> toggleFavorite(String id) async {
    if (_favorites.contains(id)) {
      _favorites.remove(id);
    } else {
      _favorites.add(id);
    }
    _notify();
    try {
      final prefs = await SharedPreferences.getInstance();
      await prefs.setStringList('favorite_torrents', _favorites.toList());
    } catch (_) {}
  }

  void handleCardTap(
    String id, {
    required bool ctrlPressed,
    required bool shiftPressed,
  }) {
    final visible = visibleTorrents;
    if (shiftPressed && _lastClickedId != null) {
      final idxA = visible.indexWhere((t) => t.id == _lastClickedId);
      final idxB = visible.indexWhere((t) => t.id == id);
      if (idxA != -1 && idxB != -1) {
        final start = idxA < idxB ? idxA : idxB;
        final end = idxA > idxB ? idxA : idxB;
        if (!ctrlPressed) {
          _selectedIds.clear();
        }
        for (var i = start; i <= end; i++) {
          _selectedIds.add(visible[i].id);
        }
        _notify();
        return;
      }
    }
    if (ctrlPressed) {
      if (_selectedIds.contains(id)) {
        _selectedIds.remove(id);
      } else {
        _selectedIds.add(id);
      }
      _lastClickedId = id;
      _notify();
      return;
    }
    _selectedIds
      ..clear()
      ..add(id);
    _lastClickedId = id;
    openDetails(id);
  }

  void selectAllVisible() {
    _selectedIds
      ..clear()
      ..addAll(visibleTorrents.map((t) => t.id));
    _notify();
  }

  void clearSelection() {
    _selectedIds.clear();
    _notify();
  }

  void openDetails(String? id) {
    _selectedDetailId = id;
    _detailsTimer?.cancel();
    if (id == null) {
      _selectedDetails = null;
      _notify();
      return;
    }
    if (enableDaemon) {
      refreshSelectedDetails();
      _detailsTimer = Timer.periodic(
        const Duration(seconds: 1),
        (_) => refreshSelectedDetails(),
      );
    }
    _notify();
  }

  Future<void> retryDaemon() async {
    _daemonError = null;
    _notify();
    await _attachDaemon();
  }

  Future<void> _attachDaemon() async {
    try {
      await daemon.ensureStarted();
      _daemonConnected = true;
      _daemonError = null;

      await loadConfig();
      await loadCategories();
      final list = await daemon.listTorrents();
      _applyTorrentsUpdate(list);

      await _daemonExitSub?.cancel();
      _daemonExitSub = daemon.disconnectEvents.listen((msg) {
        if (_disposed) return;
        _daemonConnected = false;
        _daemonError = msg;
        _notify();
      });

      _wsSub?.cancel();
      _wsSub = daemon.snapshots.listen((snap) {
        if (_disposed) return;
        _daemonConnected = true;
        _daemonError = null;
        _globalDlBps = snap.globalDownloadBps;
        _globalUlBps = snap.globalUploadBps;
        _globalPeakDlBps = snap.globalPeakDownloadBps;
        _dhtNodes = snap.dhtNodes;
        _listenPort = snap.listenPort;
        _natStatus = snap.natStatus;
        _killswitchActive = snap.killswitchActive;
        _boundInterfaceIp = snap.boundInterfaceIp;
        _totalInFlight = snap.totalInFlight;
        _totalDiskQueue = snap.totalDiskQueue;
        _handleNotifications(snap);
        _applyTorrentsUpdate(snap.torrents);
      });
    } catch (e) {
      _daemonError = e.toString();
      _notify();
    }
  }

  void _applyTorrentsUpdate(List<TorrentSummary> list) {
    _torrents = list;
    for (final t in list) {
      _prevSummaries[t.id] = t;
    }
    final liveIds = list.map((t) => t.id).toSet();
    _selectedIds.removeWhere((id) => !liveIds.contains(id));
    if (_selectedDetailId != null && !liveIds.contains(_selectedDetailId)) {
      _selectedDetailId = null;
      _selectedDetails = null;
      _detailsTimer?.cancel();
    }
    _evaluatePostCompleteAction(list);
    _updateTaskbar(list);
    _notify();
  }

  void _evaluatePostCompleteAction(List<TorrentSummary> list) {
    final activeDownloads =
        list.where((t) => t.isActiveDownload || t.isQueued).length;
    final action = (_config?.onCompleteAction ?? 'none').toLowerCase();
    if (enableDaemon &&
        _prevActiveDownloadsCount > 0 &&
        activeDownloads == 0 &&
        action != 'none' &&
        _countdownTimer == null) {
      _startPostCompleteCountdown(action);
    } else if (activeDownloads > 0 && _countdownTimer != null) {
      cancelPostCompleteCountdown();
    }
    _prevActiveDownloadsCount = activeDownloads;
  }

  void _startPostCompleteCountdown(String action) {
    _countdownTimer?.cancel();
    _pendingPowerAction = action;
    _postCompleteCountdownSeconds = 15;
    _notify();
    _countdownTimer = Timer.periodic(const Duration(seconds: 1), (timer) async {
      final rem = (_postCompleteCountdownSeconds ?? 1) - 1;
      if (rem <= 0) {
        timer.cancel();
        _countdownTimer = null;
        final pending = _pendingPowerAction;
        _postCompleteCountdownSeconds = null;
        _pendingPowerAction = null;
        _notify();
        if (pending == 'quit') {
          await daemon.shutdown();
          if (Platform.isWindows) {
            await windowManager.setPreventClose(false);
            await windowManager.destroy();
          }
        } else if (pending == 'sleep' || pending == 'shutdown') {
          await daemon.triggerPowerAction(pending!);
        }
      } else {
        _postCompleteCountdownSeconds = rem;
        _notify();
      }
    });
  }

  void cancelPostCompleteCountdown() {
    _countdownTimer?.cancel();
    _countdownTimer = null;
    _postCompleteCountdownSeconds = null;
    _pendingPowerAction = null;
    _notify();
  }

  void _handleNotifications(WsSnapshot snap) {
    for (final t in snap.torrents) {
      final prev = _prevSummaries[t.id];
      if (prev != null) {
        if (_notifyOnComplete &&
            prev.state == 'downloading' &&
            t.state == 'seeding') {
          windowManager.showNotification(
            title: l10n.tr('Pobieranie zakończone', 'Download completed'),
            body: t.name,
          );
        }
        if (_notifyOnError && prev.state != 'error' && t.state == 'error') {
          windowManager.showNotification(
            title: l10n.tr('Błąd dysku', 'Disk error'),
            body: '${t.name}: ${t.errorMessage ?? ''}',
          );
        }
      }
    }

    if (_notifyOnRss) {
      for (final m in snap.recentRssMatches) {
        if (_seenRssNotifyIds.add(m.id)) {
          windowManager.showNotification(
            title: l10n.tr('Nowy element z RSS (${m.feedName})',
                'New RSS item (${m.feedName})'),
            body: m.title,
          );
        }
      }
    }
  }

  void _updateTaskbar(List<TorrentSummary> list) {
    if (!Platform.isWindows) return;
    final active = list.where((t) => t.isActiveDownload).toList();
    if (active.isEmpty) {
      windowManager.setTaskbarProgress(active: false, progress: 0.0);
      return;
    }
    var totalDone = 0;
    var totalAll = 0;
    for (final t in active) {
      totalDone += t.downloadedBytes;
      totalAll += t.totalBytes;
    }
    final prog = totalAll > 0 ? (totalDone / totalAll).clamp(0.0, 1.0) : 0.0;
    windowManager.setTaskbarProgress(active: true, progress: prog);
  }

  Future<void> refreshSelectedDetails() async {
    final id = _selectedDetailId;
    if (id == null || !enableDaemon) return;
    try {
      final det = await daemon.getDetails(id);
      if (_selectedDetailId == id && !_disposed) {
        _selectedDetails = det;
        _notify();
      }
    } catch (_) {}
  }

  Future<void> toggleSpeedMode() async {
    _ecoMode = !_ecoMode;
    _notify();
    if (!enableDaemon) return;
    final cur = _config ?? await daemon.getConfig();
    final updated = _ecoMode
        ? cur.copyWith(maxDownloadKbps: 512, maxUploadKbps: 128)
        : cur.copyWith(maxDownloadKbps: 0, maxUploadKbps: 0);
    await saveConfig(updated);
  }

  Future<void> loadConfig() async {
    if (!enableDaemon) return;
    try {
      _config = await daemon.getConfig();
      _ecoMode = (_config?.maxDownloadKbps ?? 0) > 0 &&
          (_config?.maxDownloadKbps ?? 0) <= 512;
      _notify();
    } catch (_) {}
  }

  Future<void> saveConfig(EngineConfig cfg) async {
    if (!enableDaemon) {
      _config = cfg;
      _notify();
      return;
    }
    _config = await daemon.updateConfig(cfg);
    try {
      final prefs = await SharedPreferences.getInstance();
      await prefs.setString('api_auth_token', _config!.apiAuthToken.trim());
    } catch (_) {}
    _notify();
  }

  Future<void> loadCategories() async {
    if (!enableDaemon) return;
    try {
      _categories = await daemon.getCategories();
      _notify();
    } catch (_) {}
  }

  Future<void> saveCategories(List<CategoryConfig> cats) async {
    _categories = cats;
    _notify();
    if (!enableDaemon) return;
    _categories = await daemon.updateCategories(cats);
    _notify();
  }

  Future<void> loadRssData() async {
    if (!enableDaemon) return;
    try {
      _rssState = await daemon.getRssState();
      _notify();
    } catch (_) {}
  }

  Future<void> refreshRssData() async {
    if (!enableDaemon) return;
    try {
      _rssState = await daemon.refreshRss();
      _notify();
    } catch (_) {}
  }

  Future<void> loadLogs() async {
    if (!enableDaemon) return;
    try {
      _logs = await daemon.getLogs();
      _notify();
    } catch (_) {}
  }

  Future<void> loadInterfaces() async {
    if (!enableDaemon) return;
    try {
      _interfaces = await daemon.getInterfaces();
      _notify();
    } catch (_) {}
  }

  Future<void> runPortCheck({String? probeUrl}) async {
    if (!enableDaemon) return;
    _portChecking = true;
    _notify();
    try {
      _portCheckResult = await daemon.checkPort(externalProbeUrl: probeUrl);
    } finally {
      _portChecking = false;
      _notify();
    }
  }

  Future<void> runUpdateCheck({String? url}) async {
    if (!enableDaemon) return;
    _checkingUpdate = true;
    _notify();
    try {
      _updateResult = await daemon.checkUpdate(url: url);
    } finally {
      _checkingUpdate = false;
      _notify();
    }
  }

  Future<void> togglePauseResumeSelected() async {
    if (_selectedIds.isEmpty || !enableDaemon) return;
    final selected =
        _torrents.where((t) => _selectedIds.contains(t.id)).toList();
    if (selected.isEmpty) return;
    final anyActive =
        selected.any((t) => t.isActiveDownload || t.state == 'seeding');
    await daemon.bulkAction(
      ids: selected.map((t) => t.id).toList(),
      action: anyActive ? 'pause' : 'resume',
    );
    _applyTorrentsUpdate(await daemon.listTorrents());
  }

  Future<void> runQueueAction(String id, String action) async {
    if (!enableDaemon) return;
    final updated = await daemon.queueAction(id, action);
    _applyTorrentsUpdate(updated);
    await refreshSelectedDetails();
  }

  Future<void> loadSearchProviders() async {
    if (!enableDaemon) return;
    try {
      _searchProviders = await daemon.getSearchProviders();
      _notify();
    } catch (_) {}
  }

  Future<void> saveSearchProviders(List<SearchProvider> list) async {
    _searchProviders = list;
    _notify();
    if (!enableDaemon) return;
    _searchProviders = await daemon.updateSearchProviders(list);
    _notify();
  }

  Future<void> runSearch({
    required String query,
    String category = '',
    int minSeeders = 0,
    String sortBy = 'seeders',
    List<String>? providerIds,
  }) async {
    if (query.trim().isEmpty) return;
    if (!enableDaemon) return;
    _searching = true;
    _searchErrorText = null;
    _notify();
    try {
      final res = await daemon.searchTorrents(
        query: query,
        category: category,
        minSeeders: minSeeders,
        sortBy: sortBy,
        providerIds: providerIds,
      );
      _searchResults = res.results;
      _searchErrors = res.errors;
      _lastSearchMs = res.elapsedMs;
    } catch (e) {
      _searchErrorText = e.toString().replaceFirst('Exception: ', '');
    } finally {
      _searching = false;
      _notify();
    }
  }

  Future<void> loadAutostart() async {
    if (!Platform.isWindows || !enableDaemon) return;
    _autostartEnabled = await windowManager.getAutostart();
    _notify();
  }

  Future<void> setAutostart(bool enabled) async {
    _autostartEnabled = enabled;
    _notify();
    if (Platform.isWindows && enableDaemon) {
      await windowManager.setAutostart(enabled, minimized: _minimizeToTray);
    }
  }

  Future<bool> openTorrentFolder(TorrentSummary torrent) async {
    if (!Platform.isWindows) return false;
    final base = torrent.downloadDir.trim();
    if (base.isEmpty) return false;
    final candidate =
        '$base${Platform.pathSeparator}${torrent.name}';
    if (File(candidate).existsSync() || Directory(candidate).existsSync()) {
      return windowManager.openInExplorer(candidate);
    }
    return windowManager.openInExplorer(base);
  }

  void _notify() {
    if (!_disposed) {
      notifyListeners();
    }
  }

  @override
  void dispose() {
    _disposed = true;
    _wsSub?.cancel();
    _daemonExitSub?.cancel();
    _detailsTimer?.cancel();
    _logsTimer?.cancel();
    _countdownTimer?.cancel();
    super.dispose();
  }
}
