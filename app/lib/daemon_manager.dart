import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';

import 'package:flutter/foundation.dart';
import 'package:http/http.dart' as http;
import 'package:web_socket_channel/web_socket_channel.dart';

import 'models.dart';

/// Manages the lifecycle of `tt-daemon.exe` on Windows without opening a console window,
/// parses `READY_PORT:<port>` from stdout, and streams 500ms telemetry via WebSocket.
class DaemonManager {
  DaemonManager._();
  static final DaemonManager instance = DaemonManager._();

  Process? _process;
  int? _port;
  String _authToken = '';
  String _sessionToken = '';
  Future<void>? _startingFuture;
  bool _shuttingDown = false;
  WebSocketChannel? _wsChannel;
  StreamSubscription<dynamic>? _wsSub;
  Timer? _reconnectTimer;

  final StreamController<WsSnapshot> _snapshotsController =
      StreamController<WsSnapshot>.broadcast();
  final StreamController<String> _disconnectController =
      StreamController<String>.broadcast();
  final http.Client _http = http.Client();

  Stream<WsSnapshot> get snapshots => _snapshotsController.stream;
  Stream<String> get disconnectEvents => _disconnectController.stream;
  int? get port => _port;
  bool get isReady => _port != null;

  String get _baseUrl => 'http://127.0.0.1:$_port';
  String get _activeToken =>
      _sessionToken.isNotEmpty ? _sessionToken : _authToken;

  String _generateSessionToken() {
    final rng = Random.secure();
    final bytes = List<int>.generate(24, (_) => rng.nextInt(256));
    return bytes.map((b) => b.toRadixString(16).padLeft(2, '0')).join();
  }

  void setAuthToken(String token) {
    final trimmed = token.trim();
    if (_authToken != trimmed) {
      _authToken = trimmed;
      if (_port != null && !_shuttingDown && _sessionToken.isEmpty) {
        _connectWebSocket();
      }
    }
  }

  Map<String, String> _headers({bool jsonBody = false}) {
    final map = <String, String>{};
    if (jsonBody) {
      map['Content-Type'] = 'application/json';
    }
    final tok = _activeToken;
    if (tok.isNotEmpty) {
      map['Authorization'] = 'Bearer $tok';
    }
    return map;
  }

  String _extractError(http.Response resp) {
    try {
      final decoded = jsonDecode(utf8.decode(resp.bodyBytes));
      if (decoded is Map && decoded['error'] != null) {
        return decoded['error'].toString();
      }
    } catch (_) {}
    return 'Kod HTTP ${resp.statusCode}';
  }

  Future<void> ensureStarted() {
    if (_port != null) return Future.value();
    if (_startingFuture != null) return _startingFuture!;

    final fut = _startInternal();
    _startingFuture = fut;
    return fut.whenComplete(() {
      if (identical(_startingFuture, fut)) {
        _startingFuture = null;
      }
    });
  }

  Future<void> _startInternal() async {
    if (_port != null) return;
    _shuttingDown = false;

    final exePath = _resolveDaemonExecutable();
    if (exePath == null) {
      throw StateError(
        'Nie znaleziono pliku tt-daemon.exe obok aplikacji ani w folderze engine/target/release.',
      );
    }

    final readyCompleter = Completer<int>();
    final token = _generateSessionToken();
    _sessionToken = token;

    final proc = await Process.start(
      exePath,
      const ['--port', '0'],
      environment: {'TT_AUTH_TOKEN': token},
      mode: ProcessStartMode.normal,
      runInShell: false,
    );
    _process = proc;

    proc.stdout
        .transform(utf8.decoder)
        .transform(const LineSplitter())
        .listen((line) {
      final trimmed = line.trim();
      if (trimmed.startsWith('READY_PORT:')) {
        final portStr = trimmed.substring('READY_PORT:'.length).trim();
        final parsed = int.tryParse(portStr);
        if (parsed != null && !readyCompleter.isCompleted) {
          readyCompleter.complete(parsed);
        }
      }
    });

    proc.stderr
        .transform(utf8.decoder)
        .transform(const LineSplitter())
        .listen((line) {
      debugPrint('[tt-daemon] $line');
    });

    proc.exitCode.then((code) {
      debugPrint('[tt-daemon] exited with code $code');
      if (identical(_process, proc)) {
        _process = null;
        if (!_shuttingDown && _port != null) {
          _port = null;
          _wsSub?.cancel();
          _reconnectTimer?.cancel();
          _disconnectController.add(
            'Usługa pobierania została niespodziewanie zatrzymana (kod $code).',
          );
        }
      }
    });

    _port = await readyCompleter.future.timeout(
      const Duration(seconds: 12),
      onTimeout: () {
        proc.kill();
        throw TimeoutException(
          'Silnik tt-daemon.exe nie zgłosił gotowości (READY_PORT) w wymaganym czasie.',
        );
      },
    );

    _connectWebSocket();
  }

  String? _resolveDaemonExecutable() {
    final exeDir = File(Platform.resolvedExecutable).parent.path;
    final candidates = <String>[
      '$exeDir${Platform.pathSeparator}tt-daemon.exe',
      '${Directory.current.path}${Platform.pathSeparator}tt-daemon.exe',
      '${Directory.current.path}${Platform.pathSeparator}..${Platform.pathSeparator}engine${Platform.pathSeparator}target${Platform.pathSeparator}release${Platform.pathSeparator}tt-daemon.exe',
      '${Directory.current.path}${Platform.pathSeparator}engine${Platform.pathSeparator}target${Platform.pathSeparator}release${Platform.pathSeparator}tt-daemon.exe',
    ];

    for (final path in candidates) {
      final file = File(path);
      if (file.existsSync()) {
        return file.absolute.path;
      }
    }
    return null;
  }

  void _connectWebSocket() {
    if (_shuttingDown || _port == null) return;
    _wsSub?.cancel();

    try {
      final tok = _activeToken;
      final tokenPart =
          tok.isNotEmpty ? '?token=${Uri.encodeQueryComponent(tok)}' : '';
      final uri = Uri.parse('ws://127.0.0.1:$_port/api/ws$tokenPart');
      final channel = WebSocketChannel.connect(uri);
      _wsChannel = channel;
      _wsSub = channel.stream.listen(
        (raw) {
          if (raw is String) {
            try {
              final decoded = jsonDecode(raw) as Map<String, dynamic>;
              _snapshotsController.add(WsSnapshot.fromJson(decoded));
            } catch (e) {
              debugPrint('WS JSON parse error: $e');
            }
          }
        },
        onError: (_) => _scheduleReconnect(),
        onDone: _scheduleReconnect,
      );
    } catch (_) {
      _scheduleReconnect();
    }
  }

  void _scheduleReconnect() {
    if (_shuttingDown) return;
    _reconnectTimer?.cancel();
    _reconnectTimer = Timer(const Duration(seconds: 1), _connectWebSocket);
  }

  Future<List<TorrentSummary>> listTorrents() async {
    final resp = await _http
        .get(Uri.parse('$_baseUrl/api/torrents'), headers: _headers())
        .timeout(const Duration(seconds: 5));
    if (resp.statusCode != 200) {
      throw Exception('Błąd pobierania listy torrentów (${resp.statusCode})');
    }
    final list = jsonDecode(utf8.decode(resp.bodyBytes)) as List<dynamic>;
    return list
        .map((e) => TorrentSummary.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  Future<TorrentPreview> previewTorrent(String torrentPath) async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/torrents/preview'),
          headers: _headers(jsonBody: true),
          body: jsonEncode({'torrent_path': torrentPath.trim()}),
        )
        .timeout(const Duration(seconds: 6));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    final decoded = jsonDecode(utf8.decode(resp.bodyBytes));
    return TorrentPreview.fromJson(decoded as Map<String, dynamic>);
  }

  Future<TorrentSummary> addTorrent({
    String? torrentPath,
    String? magnetUri,
    String? downloadDir,
    List<int>? selectedFiles,
    List<int>? filePriorities,
    bool sequential = false,
    String? category,
    List<String>? tags,
  }) async {
    final body = jsonEncode({
      if (torrentPath != null && torrentPath.trim().isNotEmpty)
        'torrent_path': torrentPath.trim(),
      if (magnetUri != null && magnetUri.trim().isNotEmpty)
        'magnet_uri': magnetUri.trim(),
      if (downloadDir != null && downloadDir.trim().isNotEmpty)
        'download_dir': downloadDir.trim(),
      'selected_files': ?selectedFiles,
      'file_priorities': ?filePriorities,
      'sequential': sequential,
      if (category != null && category.trim().isNotEmpty)
        'category': category.trim(),
      if (tags != null && tags.isNotEmpty) 'tags': tags,
    });
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/torrents'),
          headers: _headers(jsonBody: true),
          body: body,
        )
        .timeout(const Duration(seconds: 10));

    if (resp.statusCode != 200 && resp.statusCode != 201) {
      throw Exception(_extractError(resp));
    }
    final decoded = jsonDecode(utf8.decode(resp.bodyBytes));
    return TorrentSummary.fromJson(decoded as Map<String, dynamic>);
  }

  Future<TorrentSummary> updateTorrentOptions(
    String id, {
    bool? sequential,
    List<int>? selectedFiles,
    List<int>? filePriorities,
    int? maxDownloadKbps,
    int? maxUploadKbps,
    double? ratioLimit,
    int? seedingTimeLimitMins,
    bool? superSeeding,
    String? category,
    List<String>? tags,
  }) async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/torrents/$id/options'),
          headers: _headers(jsonBody: true),
          body: jsonEncode({
            'sequential': ?sequential,
            'selected_files': ?selectedFiles,
            'file_priorities': ?filePriorities,
            'max_download_kbps': ?maxDownloadKbps,
            'max_upload_kbps': ?maxUploadKbps,
            'ratio_limit': ?ratioLimit,
            'seeding_time_limit_mins': ?seedingTimeLimitMins,
            'super_seeding': ?superSeeding,
            'category': ?category,
            'tags': ?tags,
          }),
        )
        .timeout(const Duration(seconds: 5));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    final decoded = jsonDecode(utf8.decode(resp.bodyBytes));
    return TorrentSummary.fromJson(decoded as Map<String, dynamic>);
  }

  Future<void> pauseTorrent(String id) async {
    await _http
        .post(Uri.parse('$_baseUrl/api/torrents/$id/pause'), headers: _headers())
        .timeout(const Duration(seconds: 5));
  }

  Future<void> resumeTorrent(String id) async {
    await _http
        .post(
          Uri.parse('$_baseUrl/api/torrents/$id/resume'),
          headers: _headers(),
        )
        .timeout(const Duration(seconds: 5));
  }

  Future<void> forceRecheck(String id) async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/torrents/$id/recheck'),
          headers: _headers(),
        )
        .timeout(const Duration(seconds: 5));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
  }

  Future<TorrentSummary> moveStorage(String id, String newDir) async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/torrents/$id/move'),
          headers: _headers(jsonBody: true),
          body: jsonEncode({'new_dir': newDir.trim()}),
        )
        .timeout(const Duration(seconds: 60));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    final decoded = jsonDecode(utf8.decode(resp.bodyBytes));
    return TorrentSummary.fromJson(decoded as Map<String, dynamic>);
  }

  Future<List<TorrentSummary>> queueAction(String id, String action) async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/torrents/$id/queue'),
          headers: _headers(jsonBody: true),
          body: jsonEncode({'action': action}),
        )
        .timeout(const Duration(seconds: 5));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    final list = jsonDecode(utf8.decode(resp.bodyBytes)) as List<dynamic>;
    return list
        .map((e) => TorrentSummary.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  Future<int> bulkAction({
    required List<String> ids,
    required String action,
    bool deleteFiles = false,
    String? category,
    List<String>? tags,
  }) async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/torrents/bulk'),
          headers: _headers(jsonBody: true),
          body: jsonEncode({
            'ids': ids,
            'action': action,
            'delete_files': deleteFiles,
            'category': ?category,
            'tags': ?tags,
          }),
        )
        .timeout(const Duration(seconds: 15));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    final decoded =
        jsonDecode(utf8.decode(resp.bodyBytes)) as Map<String, dynamic>;
    return (decoded['processed'] as num?)?.toInt() ?? 0;
  }

  Future<CreateTorrentResult> createTorrent({
    required String sourcePath,
    required String outputPath,
    String format = 'v1',
    int pieceLength = 0,
    List<String> trackers = const [],
    List<String> webSeeds = const [],
    String comment = '',
    bool isPrivate = false,
    bool startSeeding = false,
  }) async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/torrents/create'),
          headers: _headers(jsonBody: true),
          body: jsonEncode({
            'source_path': sourcePath.trim(),
            'output_path': outputPath.trim(),
            'format': format,
            'piece_length': pieceLength,
            'trackers': trackers,
            'web_seeds': webSeeds,
            'comment': comment.trim().isEmpty ? null : comment.trim(),
            'is_private': isPrivate,
            'start_seeding': startSeeding,
          }),
        )
        .timeout(const Duration(seconds: 120));
    if (resp.statusCode != 200 && resp.statusCode != 201) {
      throw Exception(_extractError(resp));
    }
    final decoded =
        jsonDecode(utf8.decode(resp.bodyBytes)) as Map<String, dynamic>;
    return CreateTorrentResult.fromJson(decoded);
  }

  Future<void> deleteTorrent(String id, {bool deleteFiles = false}) async {
    await _http
        .delete(
          Uri.parse('$_baseUrl/api/torrents/$id?delete_files=$deleteFiles'),
          headers: _headers(),
        )
        .timeout(const Duration(seconds: 8));
  }

  Future<TorrentDetails> getDetails(String id) async {
    final resp = await _http
        .get(
          Uri.parse('$_baseUrl/api/torrents/$id/details'),
          headers: _headers(),
        )
        .timeout(const Duration(seconds: 5));
    if (resp.statusCode != 200) {
      throw Exception('Nie udało się pobrać szczegółów torrenta');
    }
    final map =
        jsonDecode(utf8.decode(resp.bodyBytes)) as Map<String, dynamic>;
    return TorrentDetails.fromJson(map);
  }

  Future<void> reannounceTorrent(String id) async {
    await _http
        .post(
          Uri.parse('$_baseUrl/api/torrents/$id/reannounce'),
          headers: _headers(),
        )
        .timeout(const Duration(seconds: 5));
  }

  Future<void> addTracker(String id, String url) async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/torrents/$id/trackers'),
          headers: _headers(jsonBody: true),
          body: jsonEncode({'url': url.trim()}),
        )
        .timeout(const Duration(seconds: 5));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
  }

  Future<void> pauseAll() async {
    await _http
        .post(Uri.parse('$_baseUrl/api/pause-all'), headers: _headers())
        .timeout(const Duration(seconds: 5));
  }

  Future<void> resumeAll() async {
    await _http
        .post(Uri.parse('$_baseUrl/api/resume-all'), headers: _headers())
        .timeout(const Duration(seconds: 5));
  }

  Future<EngineConfig> getConfig() async {
    final resp = await _http
        .get(Uri.parse('$_baseUrl/api/config'), headers: _headers())
        .timeout(const Duration(seconds: 5));
    if (resp.statusCode != 200) {
      throw Exception('Nie udało się odczytać konfiguracji silnika');
    }
    final map =
        jsonDecode(utf8.decode(resp.bodyBytes)) as Map<String, dynamic>;
    final cfg = EngineConfig.fromJson(map);
    if (cfg.apiAuthToken.isNotEmpty) {
      _authToken = cfg.apiAuthToken;
    }
    return cfg;
  }

  Future<EngineConfig> updateConfig(EngineConfig cfg) async {
    final resp = await _http
        .put(
          Uri.parse('$_baseUrl/api/config'),
          headers: _headers(jsonBody: true),
          body: jsonEncode(cfg.toJson()),
        )
        .timeout(const Duration(seconds: 5));
    if (resp.statusCode != 200) {
      throw Exception('Nie udało się zapisać konfiguracji silnika');
    }
    final map =
        jsonDecode(utf8.decode(resp.bodyBytes)) as Map<String, dynamic>;
    final saved = EngineConfig.fromJson(map);
    setAuthToken(saved.apiAuthToken);
    return saved;
  }

  Future<List<CategoryConfig>> getCategories() async {
    final resp = await _http
        .get(Uri.parse('$_baseUrl/api/categories'), headers: _headers())
        .timeout(const Duration(seconds: 5));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    final list = jsonDecode(utf8.decode(resp.bodyBytes)) as List<dynamic>;
    return list
        .map((e) => CategoryConfig.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  Future<List<CategoryConfig>> updateCategories(
    List<CategoryConfig> categories,
  ) async {
    final resp = await _http
        .put(
          Uri.parse('$_baseUrl/api/categories'),
          headers: _headers(jsonBody: true),
          body: jsonEncode(categories.map((e) => e.toJson()).toList()),
        )
        .timeout(const Duration(seconds: 5));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    final list = jsonDecode(utf8.decode(resp.bodyBytes)) as List<dynamic>;
    return list
        .map((e) => CategoryConfig.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  Future<RssState> getRssState() async {
    final resp = await _http
        .get(Uri.parse('$_baseUrl/api/rss'), headers: _headers())
        .timeout(const Duration(seconds: 5));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    return RssState.fromJson(
      jsonDecode(utf8.decode(resp.bodyBytes)) as Map<String, dynamic>,
    );
  }

  Future<RssFeed> addRssFeed({required String url, String? name}) async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/rss/feeds'),
          headers: _headers(jsonBody: true),
          body: jsonEncode({
            'url': url.trim(),
            if (name != null && name.trim().isNotEmpty) 'name': name.trim(),
          }),
        )
        .timeout(const Duration(seconds: 10));
    if (resp.statusCode != 200 && resp.statusCode != 201) {
      throw Exception(_extractError(resp));
    }
    return RssFeed.fromJson(
      jsonDecode(utf8.decode(resp.bodyBytes)) as Map<String, dynamic>,
    );
  }

  Future<void> deleteRssFeed(String id) async {
    await _http
        .delete(Uri.parse('$_baseUrl/api/rss/feeds/$id'), headers: _headers())
        .timeout(const Duration(seconds: 5));
  }

  Future<RssRule> addRssRule({
    required String name,
    String? feedId,
    String contains = '',
    String regexPattern = '',
    String notContains = '',
    String category = '',
    String downloadDir = '',
    bool enabled = true,
  }) async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/rss/rules'),
          headers: _headers(jsonBody: true),
          body: jsonEncode({
            'name': name.trim(),
            if (feedId != null && feedId.isNotEmpty) 'feed_id': feedId,
            'contains': contains.trim(),
            'regex_pattern': regexPattern.trim(),
            'not_contains': notContains.trim(),
            'category': category.trim(),
            'download_dir': downloadDir.trim(),
            'enabled': enabled,
          }),
        )
        .timeout(const Duration(seconds: 8));
    if (resp.statusCode != 200 && resp.statusCode != 201) {
      throw Exception(_extractError(resp));
    }
    return RssRule.fromJson(
      jsonDecode(utf8.decode(resp.bodyBytes)) as Map<String, dynamic>,
    );
  }

  Future<void> deleteRssRule(String id) async {
    await _http
        .delete(Uri.parse('$_baseUrl/api/rss/rules/$id'), headers: _headers())
        .timeout(const Duration(seconds: 5));
  }

  Future<RssState> refreshRss() async {
    final resp = await _http
        .post(Uri.parse('$_baseUrl/api/rss/refresh'), headers: _headers())
        .timeout(const Duration(seconds: 20));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    return RssState.fromJson(
      jsonDecode(utf8.decode(resp.bodyBytes)) as Map<String, dynamic>,
    );
  }

  Future<TorrentSummary> downloadRssItem(
    String link, {
    String? category,
  }) async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/rss/download'),
          headers: _headers(jsonBody: true),
          body: jsonEncode({
            'link': link.trim(),
            if (category != null && category.isNotEmpty) 'category': category,
          }),
        )
        .timeout(const Duration(seconds: 12));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    return TorrentSummary.fromJson(
      jsonDecode(utf8.decode(resp.bodyBytes)) as Map<String, dynamic>,
    );
  }

  Future<List<LogEntry>> getLogs({int? afterId}) async {
    final q = afterId != null ? '?after_id=$afterId' : '';
    final resp = await _http
        .get(Uri.parse('$_baseUrl/api/logs$q'), headers: _headers())
        .timeout(const Duration(seconds: 5));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    final list = jsonDecode(utf8.decode(resp.bodyBytes)) as List<dynamic>;
    return list
        .map((e) => LogEntry.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  Future<int> exportLogs(String path) async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/logs/export'),
          headers: _headers(jsonBody: true),
          body: jsonEncode({'path': path}),
        )
        .timeout(const Duration(seconds: 8));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    final map = jsonDecode(utf8.decode(resp.bodyBytes)) as Map<String, dynamic>;
    return (map['exported'] as num?)?.toInt() ?? 0;
  }

  Future<PortCheckResult> checkPort({String? externalProbeUrl}) async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/port-check'),
          headers: _headers(jsonBody: true),
          body: jsonEncode({
            if (externalProbeUrl != null && externalProbeUrl.trim().isNotEmpty)
              'external_probe_url': externalProbeUrl.trim(),
          }),
        )
        .timeout(const Duration(seconds: 12));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    return PortCheckResult.fromJson(
      jsonDecode(utf8.decode(resp.bodyBytes)) as Map<String, dynamic>,
    );
  }

  Future<List<NetworkInterfaceInfo>> getInterfaces() async {
    final resp = await _http
        .get(Uri.parse('$_baseUrl/api/interfaces'), headers: _headers())
        .timeout(const Duration(seconds: 5));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    final list = jsonDecode(utf8.decode(resp.bodyBytes)) as List<dynamic>;
    return list
        .map((e) => NetworkInterfaceInfo.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  Future<UpdateCheckResult> checkUpdate({
    String? url,
    String currentVersion = '1.0.0',
  }) async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/check-update'),
          headers: _headers(jsonBody: true),
          body: jsonEncode({
            if (url != null && url.trim().isNotEmpty) 'url': url.trim(),
            'current_version': currentVersion,
          }),
        )
        .timeout(const Duration(seconds: 12));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    return UpdateCheckResult.fromJson(
      jsonDecode(utf8.decode(resp.bodyBytes)) as Map<String, dynamic>,
    );
  }

  Future<List<SearchProvider>> getSearchProviders() async {
    final resp = await _http
        .get(Uri.parse('$_baseUrl/api/search/providers'), headers: _headers())
        .timeout(const Duration(seconds: 5));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    final list = jsonDecode(utf8.decode(resp.bodyBytes)) as List<dynamic>;
    return list
        .map((e) => SearchProvider.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  Future<List<SearchProvider>> updateSearchProviders(
    List<SearchProvider> providers,
  ) async {
    final resp = await _http
        .put(
          Uri.parse('$_baseUrl/api/search/providers'),
          headers: _headers(jsonBody: true),
          body: jsonEncode(providers.map((e) => e.toJson()).toList()),
        )
        .timeout(const Duration(seconds: 5));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    final list = jsonDecode(utf8.decode(resp.bodyBytes)) as List<dynamic>;
    return list
        .map((e) => SearchProvider.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  Future<TestProviderResult> testSearchProvider(
    SearchProvider provider,
  ) async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/search/providers/test'),
          headers: _headers(jsonBody: true),
          body: jsonEncode(provider.toJson()),
        )
        .timeout(const Duration(seconds: 12));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    return TestProviderResult.fromJson(
      jsonDecode(utf8.decode(resp.bodyBytes)) as Map<String, dynamic>,
    );
  }

  Future<SearchResponse> searchTorrents({
    required String query,
    String category = '',
    int minSeeders = 0,
    String sortBy = 'seeders',
    List<String>? providerIds,
  }) async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/search'),
          headers: _headers(jsonBody: true),
          body: jsonEncode({
            'query': query.trim(),
            'category': category.trim(),
            'min_seeders': minSeeders,
            'sort_by': sortBy,
            if (providerIds != null && providerIds.isNotEmpty)
              'provider_ids': providerIds,
          }),
        )
        .timeout(const Duration(seconds: 18));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    return SearchResponse.fromJson(
      jsonDecode(utf8.decode(resp.bodyBytes)) as Map<String, dynamic>,
    );
  }

  Future<List<DetectedIndexer>> detectLocalIndexers() async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/search/detect-local'),
          headers: _headers(),
        )
        .timeout(const Duration(seconds: 8));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    final list = jsonDecode(utf8.decode(resp.bodyBytes)) as List<dynamic>;
    return list
        .whereType<Map<String, dynamic>>()
        .map(DetectedIndexer.fromJson)
        .toList();
  }

  Future<ImportProvidersResult> importSearchProviders(String path) async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/search/providers/import'),
          headers: _headers(jsonBody: true),
          body: jsonEncode({'path': path}),
        )
        .timeout(const Duration(seconds: 10));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    return ImportProvidersResult.fromJson(
      jsonDecode(utf8.decode(resp.bodyBytes)) as Map<String, dynamic>,
    );
  }

  Future<int> exportSearchProviders(String path) async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/search/providers/export'),
          headers: _headers(jsonBody: true),
          body: jsonEncode({'path': path}),
        )
        .timeout(const Duration(seconds: 10));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
    final decoded =
        jsonDecode(utf8.decode(resp.bodyBytes)) as Map<String, dynamic>;
    return (decoded['exported'] as num?)?.toInt() ?? 0;
  }

  Future<void> triggerPowerAction(String action) async {
    final resp = await _http
        .post(
          Uri.parse('$_baseUrl/api/system/power-action'),
          headers: _headers(jsonBody: true),
          body: jsonEncode({'action': action}),
        )
        .timeout(const Duration(seconds: 5));
    if (resp.statusCode != 200) {
      throw Exception(_extractError(resp));
    }
  }

  /// Cleanly flushes and terminates `tt-daemon.exe` so zero orphan processes remain.
  Future<void> shutdown() async {
    if (_shuttingDown) return;
    _shuttingDown = true;
    _reconnectTimer?.cancel();
    await _wsSub?.cancel();
    await _wsChannel?.sink.close();

    final p = _port;
    if (p != null) {
      try {
        await _http
            .post(
              Uri.parse('http://127.0.0.1:$p/api/shutdown'),
              headers: _headers(),
            )
            .timeout(const Duration(milliseconds: 900));
      } catch (_) {}
    }

    final proc = _process;
    if (proc != null) {
      try {
        await proc.exitCode.timeout(
          const Duration(milliseconds: 800),
          onTimeout: () {
            proc.kill(ProcessSignal.sigterm);
            return -1;
          },
        );
      } catch (_) {
        proc.kill();
      }
      _process = null;
    }
    _http.close();
  }
}
