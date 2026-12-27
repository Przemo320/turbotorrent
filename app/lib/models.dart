class SpeedPoint {
  final int timestampMs;
  final int downloadBps;
  final int uploadBps;

  const SpeedPoint({
    required this.timestampMs,
    required this.downloadBps,
    required this.uploadBps,
  });

  factory SpeedPoint.fromJson(Map<String, dynamic> json) {
    return SpeedPoint(
      timestampMs: (json['timestamp_ms'] as num?)?.toInt() ?? 0,
      downloadBps: (json['download_bps'] as num?)?.toInt() ?? 0,
      uploadBps: (json['upload_bps'] as num?)?.toInt() ?? 0,
    );
  }
}

class PreviewFileEntry {
  final int index;
  final String path;
  final int length;

  const PreviewFileEntry({
    required this.index,
    required this.path,
    required this.length,
  });

  factory PreviewFileEntry.fromJson(Map<String, dynamic> json) {
    return PreviewFileEntry(
      index: (json['index'] as num?)?.toInt() ?? 0,
      path: json['path']?.toString() ?? '',
      length: (json['length'] as num?)?.toInt() ?? 0,
    );
  }
}

class TorrentPreview {
  final String name;
  final String infoHash;
  final int totalBytes;
  final List<PreviewFileEntry> files;

  const TorrentPreview({
    required this.name,
    required this.infoHash,
    required this.totalBytes,
    required this.files,
  });

  factory TorrentPreview.fromJson(Map<String, dynamic> json) {
    final rawFiles = (json['files'] as List<dynamic>?) ?? const [];
    return TorrentPreview(
      name: json['name']?.toString() ?? '',
      infoHash: json['info_hash']?.toString() ?? '',
      totalBytes: (json['total_bytes'] as num?)?.toInt() ?? 0,
      files: rawFiles
          .map((e) => PreviewFileEntry.fromJson(e as Map<String, dynamic>))
          .toList(),
    );
  }
}

class TorrentSummary {
  final String id;
  final String infoHash;
  final String name;
  final String state;
  final double progress;
  final int totalBytes;
  final int downloadedBytes;
  final int uploadedBytes;
  final int downloadBps;
  final int uploadBps;
  final int peakDownloadBps;
  final int seedsConnected;
  final int peersConnected;
  final int seedsKnown;
  final int leechersKnown;
  final int completedKnown;
  final int? etaSeconds;
  final double ratio;
  final int inFlightRequests;
  final int diskQueueDepth;
  final bool endgame;
  final bool sequential;
  final String downloadDir;
  final int addedAtUnix;
  final String? errorMessage;
  final int queuePosition;
  final int maxDownloadKbps;
  final int maxUploadKbps;
  final double? ratioLimit;
  final int? seedingTimeLimitMins;
  final int seededSeconds;
  final bool superSeeding;
  final String category;
  final List<String> tags;

  const TorrentSummary({
    required this.id,
    required this.infoHash,
    required this.name,
    required this.state,
    required this.progress,
    required this.totalBytes,
    required this.downloadedBytes,
    required this.uploadedBytes,
    required this.downloadBps,
    required this.uploadBps,
    required this.peakDownloadBps,
    required this.seedsConnected,
    required this.peersConnected,
    required this.seedsKnown,
    required this.leechersKnown,
    this.completedKnown = 0,
    required this.etaSeconds,
    required this.ratio,
    required this.inFlightRequests,
    required this.diskQueueDepth,
    required this.endgame,
    required this.sequential,
    required this.downloadDir,
    required this.addedAtUnix,
    required this.errorMessage,
    this.queuePosition = 0,
    this.maxDownloadKbps = 0,
    this.maxUploadKbps = 0,
    this.ratioLimit,
    this.seedingTimeLimitMins,
    this.seededSeconds = 0,
    this.superSeeding = false,
    this.category = '',
    this.tags = const [],
  });

  bool get isCompleted => state == 'seeding' || progress >= 0.9999;
  bool get isActiveDownload =>
      state == 'downloading' ||
      state == 'fetching_metadata' ||
      state == 'checking';
  bool get isPaused => state == 'paused';
  bool get isQueued => state == 'queued';
  bool get isError => state == 'error';

  factory TorrentSummary.fromJson(Map<String, dynamic> json) {
    final rawTags = (json['tags'] as List<dynamic>?) ?? const [];
    return TorrentSummary(
      id: json['id']?.toString() ?? '',
      infoHash: json['info_hash']?.toString() ?? '',
      name: json['name']?.toString() ?? 'Nieznany torrent',
      state: json['state']?.toString() ?? 'downloading',
      progress: (json['progress'] as num?)?.toDouble() ?? 0.0,
      totalBytes: (json['total_bytes'] as num?)?.toInt() ?? 0,
      downloadedBytes: (json['downloaded_bytes'] as num?)?.toInt() ?? 0,
      uploadedBytes: (json['uploaded_bytes'] as num?)?.toInt() ?? 0,
      downloadBps: (json['download_bps'] as num?)?.toInt() ?? 0,
      uploadBps: (json['upload_bps'] as num?)?.toInt() ?? 0,
      peakDownloadBps: (json['peak_download_bps'] as num?)?.toInt() ?? 0,
      seedsConnected: (json['seeds_connected'] as num?)?.toInt() ?? 0,
      peersConnected: (json['peers_connected'] as num?)?.toInt() ?? 0,
      seedsKnown: (json['seeds_known'] as num?)?.toInt() ?? 0,
      leechersKnown: (json['leechers_known'] as num?)?.toInt() ?? 0,
      completedKnown: (json['completed_known'] as num?)?.toInt() ?? 0,
      etaSeconds: (json['eta_seconds'] as num?)?.toInt(),
      ratio: (json['ratio'] as num?)?.toDouble() ?? 0.0,
      inFlightRequests: (json['in_flight_requests'] as num?)?.toInt() ?? 0,
      diskQueueDepth: (json['disk_queue_depth'] as num?)?.toInt() ?? 0,
      endgame: json['endgame'] == true,
      sequential: json['sequential'] == true,
      downloadDir: json['download_dir']?.toString() ?? '',
      addedAtUnix: (json['added_at_unix'] as num?)?.toInt() ?? 0,
      errorMessage: json['error_message']?.toString(),
      queuePosition: (json['queue_position'] as num?)?.toInt() ?? 0,
      maxDownloadKbps: (json['max_download_kbps'] as num?)?.toInt() ?? 0,
      maxUploadKbps: (json['max_upload_kbps'] as num?)?.toInt() ?? 0,
      ratioLimit: (json['ratio_limit'] as num?)?.toDouble(),
      seedingTimeLimitMins:
          (json['seeding_time_limit_mins'] as num?)?.toInt(),
      seededSeconds: (json['seeded_seconds'] as num?)?.toInt() ?? 0,
      superSeeding: json['super_seeding'] == true,
      category: json['category']?.toString() ?? '',
      tags: rawTags.map((e) => e.toString()).where((s) => s.isNotEmpty).toList(),
    );
  }
}

class FileDetail {
  final int index;
  final String path;
  final int length;
  final int downloadedBytes;
  final double progress;
  final bool selected;
  final int priority; // 0 = skip, 1 = normal, 7 = high

  const FileDetail({
    required this.index,
    required this.path,
    required this.length,
    required this.downloadedBytes,
    required this.progress,
    required this.selected,
    this.priority = 1,
  });

  factory FileDetail.fromJson(Map<String, dynamic> json) {
    final sel = json['selected'] != false;
    final prio = (json['priority'] as num?)?.toInt() ?? (sel ? 1 : 0);
    return FileDetail(
      index: (json['index'] as num?)?.toInt() ?? 0,
      path: json['path']?.toString() ?? '',
      length: (json['length'] as num?)?.toInt() ?? 0,
      downloadedBytes: (json['downloaded_bytes'] as num?)?.toInt() ?? 0,
      progress: (json['progress'] as num?)?.toDouble() ?? 0.0,
      selected: prio > 0,
      priority: prio,
    );
  }
}

class PeerDetail {
  final String addr;
  final String client;
  final int downloadBps;
  final int uploadBps;
  final double progress;
  final int inFlight;
  final int pipelineLimit;
  final int rttMs;
  final bool isSeed;
  final bool peerChoking;
  final bool snubbed;
  final String source;

  const PeerDetail({
    required this.addr,
    required this.client,
    required this.downloadBps,
    required this.uploadBps,
    required this.progress,
    required this.inFlight,
    required this.pipelineLimit,
    required this.rttMs,
    required this.isSeed,
    required this.peerChoking,
    required this.snubbed,
    required this.source,
  });

  factory PeerDetail.fromJson(Map<String, dynamic> json) {
    return PeerDetail(
      addr: json['addr']?.toString() ?? '',
      client: json['client']?.toString() ?? 'Peer Wire',
      downloadBps: (json['download_bps'] as num?)?.toInt() ?? 0,
      uploadBps: (json['upload_bps'] as num?)?.toInt() ?? 0,
      progress: (json['progress'] as num?)?.toDouble() ?? 0.0,
      inFlight: (json['in_flight'] as num?)?.toInt() ?? 0,
      pipelineLimit: (json['pipeline_limit'] as num?)?.toInt() ?? 8,
      rttMs: (json['rtt_ms'] as num?)?.toInt() ?? 0,
      isSeed: json['is_seed'] == true,
      peerChoking: json['peer_choking'] == true,
      snubbed: json['snubbed'] == true,
      source: json['source']?.toString() ?? 'swarm',
    );
  }
}

class TrackerDetail {
  final String url;
  final String kind;
  final String status;
  final int peersFound;
  final int seeders;
  final int leechers;
  final int completedDownloads;

  const TrackerDetail({
    required this.url,
    required this.kind,
    required this.status,
    required this.peersFound,
    required this.seeders,
    required this.leechers,
    this.completedDownloads = 0,
  });

  factory TrackerDetail.fromJson(Map<String, dynamic> json) {
    return TrackerDetail(
      url: json['url']?.toString() ?? '',
      kind: json['kind']?.toString() ?? 'HTTP/HTTPS',
      status: json['status']?.toString() ?? '',
      peersFound: (json['peers_found'] as num?)?.toInt() ?? 0,
      seeders: (json['seeders'] as num?)?.toInt() ?? 0,
      leechers: (json['leechers'] as num?)?.toInt() ?? 0,
      completedDownloads: (json['completed_downloads'] as num?)?.toInt() ?? 0,
    );
  }
}

class TorrentDetails {
  final TorrentSummary summary;
  final List<FileDetail> files;
  final List<PeerDetail> peers;
  final List<TrackerDetail> trackers;
  final List<SpeedPoint> speedHistory;
  final int diskQueueDepth;
  final int inFlightRequests;
  final int pieceCount;
  final int piecesCompleted;
  final int pieceLength;
  final int dhtNodes;
  final List<int> pieceStates;
  final String magnetUri;

  const TorrentDetails({
    required this.summary,
    required this.files,
    required this.peers,
    required this.trackers,
    required this.speedHistory,
    required this.diskQueueDepth,
    required this.inFlightRequests,
    required this.pieceCount,
    required this.piecesCompleted,
    required this.pieceLength,
    required this.dhtNodes,
    this.pieceStates = const [],
    this.magnetUri = '',
  });

  factory TorrentDetails.fromJson(Map<String, dynamic> json) {
    final filesRaw = (json['files'] as List<dynamic>?) ?? const [];
    final peersRaw = (json['peers'] as List<dynamic>?) ?? const [];
    final trackersRaw = (json['trackers'] as List<dynamic>?) ?? const [];
    final historyRaw = (json['speed_history'] as List<dynamic>?) ?? const [];
    final pieceStatesRaw = (json['piece_states'] as List<dynamic>?) ?? const [];

    return TorrentDetails(
      summary: TorrentSummary.fromJson(
        (json['summary'] as Map<String, dynamic>?) ?? const {},
      ),
      files: filesRaw
          .map((e) => FileDetail.fromJson(e as Map<String, dynamic>))
          .toList(),
      peers: peersRaw
          .map((e) => PeerDetail.fromJson(e as Map<String, dynamic>))
          .toList(),
      trackers: trackersRaw
          .map((e) => TrackerDetail.fromJson(e as Map<String, dynamic>))
          .toList(),
      speedHistory: historyRaw
          .map((e) => SpeedPoint.fromJson(e as Map<String, dynamic>))
          .toList(),
      diskQueueDepth: (json['disk_queue_depth'] as num?)?.toInt() ?? 0,
      inFlightRequests: (json['in_flight_requests'] as num?)?.toInt() ?? 0,
      pieceCount: (json['piece_count'] as num?)?.toInt() ?? 0,
      piecesCompleted: (json['pieces_completed'] as num?)?.toInt() ?? 0,
      pieceLength: (json['piece_length'] as num?)?.toInt() ?? 0,
      dhtNodes: (json['dht_nodes'] as num?)?.toInt() ?? 0,
      pieceStates: pieceStatesRaw.map((e) => (e as num).toInt()).toList(),
      magnetUri: json['magnet_uri']?.toString() ?? '',
    );
  }
}

class RssMatchNotification {
  final String id;
  final String title;
  final String feedName;
  final String torrentId;
  final int timestampMs;

  const RssMatchNotification({
    required this.id,
    required this.title,
    required this.feedName,
    required this.torrentId,
    required this.timestampMs,
  });

  factory RssMatchNotification.fromJson(Map<String, dynamic> json) {
    return RssMatchNotification(
      id: json['id']?.toString() ?? '',
      title: json['title']?.toString() ?? '',
      feedName: json['feed_name']?.toString() ?? '',
      torrentId: json['torrent_id']?.toString() ?? '',
      timestampMs: (json['timestamp_ms'] as num?)?.toInt() ?? 0,
    );
  }
}

class WsSnapshot {
  final int timestampMs;
  final int globalDownloadBps;
  final int globalUploadBps;
  final int globalPeakDownloadBps;
  final int totalInFlight;
  final int totalDiskQueue;
  final int dhtNodes;
  final int listenPort;
  final String natStatus;
  final int blockedIpsCount;
  final bool killswitchActive;
  final String? boundInterfaceIp;
  final int queuedCount;
  final int bannedPeersCount;
  final List<RssMatchNotification> recentRssMatches;
  final List<TorrentSummary> torrents;

  const WsSnapshot({
    required this.timestampMs,
    required this.globalDownloadBps,
    required this.globalUploadBps,
    required this.globalPeakDownloadBps,
    required this.totalInFlight,
    required this.totalDiskQueue,
    required this.dhtNodes,
    required this.listenPort,
    required this.natStatus,
    required this.blockedIpsCount,
    this.killswitchActive = false,
    this.boundInterfaceIp,
    this.queuedCount = 0,
    this.bannedPeersCount = 0,
    this.recentRssMatches = const [],
    required this.torrents,
  });

  factory WsSnapshot.fromJson(Map<String, dynamic> json) {
    final list = (json['torrents'] as List<dynamic>?) ?? const [];
    final rssList = (json['recent_rss_matches'] as List<dynamic>?) ?? const [];
    return WsSnapshot(
      timestampMs: (json['timestamp_ms'] as num?)?.toInt() ?? 0,
      globalDownloadBps: (json['global_download_bps'] as num?)?.toInt() ?? 0,
      globalUploadBps: (json['global_upload_bps'] as num?)?.toInt() ?? 0,
      globalPeakDownloadBps:
          (json['global_peak_download_bps'] as num?)?.toInt() ?? 0,
      totalInFlight: (json['total_in_flight'] as num?)?.toInt() ?? 0,
      totalDiskQueue: (json['total_disk_queue'] as num?)?.toInt() ?? 0,
      dhtNodes: (json['dht_nodes'] as num?)?.toInt() ?? 0,
      listenPort: (json['listen_port'] as num?)?.toInt() ?? 0,
      natStatus: json['nat_status']?.toString() ?? '',
      blockedIpsCount: (json['blocked_ips_count'] as num?)?.toInt() ?? 0,
      killswitchActive: json['killswitch_active'] == true,
      boundInterfaceIp: json['bound_interface_ip']?.toString(),
      queuedCount: (json['queued_count'] as num?)?.toInt() ?? 0,
      bannedPeersCount: (json['banned_peers_count'] as num?)?.toInt() ?? 0,
      recentRssMatches: rssList
          .map((e) => RssMatchNotification.fromJson(e as Map<String, dynamic>))
          .toList(),
      torrents: list
          .map((e) => TorrentSummary.fromJson(e as Map<String, dynamic>))
          .toList(),
    );
  }
}

class CategoryConfig {
  final String name;
  final String colorHex;
  final String downloadDir;

  const CategoryConfig({
    required this.name,
    required this.colorHex,
    this.downloadDir = '',
  });

  CategoryConfig copyWith({
    String? name,
    String? colorHex,
    String? downloadDir,
  }) {
    return CategoryConfig(
      name: name ?? this.name,
      colorHex: colorHex ?? this.colorHex,
      downloadDir: downloadDir ?? this.downloadDir,
    );
  }

  factory CategoryConfig.fromJson(Map<String, dynamic> json) {
    return CategoryConfig(
      name: json['name']?.toString() ?? '',
      colorHex: json['color_hex']?.toString() ?? '#5C93FF',
      downloadDir: json['download_dir']?.toString() ?? '',
    );
  }

  Map<String, dynamic> toJson() => {
        'name': name,
        'color_hex': colorHex,
        'download_dir': downloadDir,
      };
}

class RssFeedItem {
  final String title;
  final String link;
  final String magnetOrTorrent;
  final String pubDate;
  final bool downloaded;

  const RssFeedItem({
    required this.title,
    required this.link,
    required this.magnetOrTorrent,
    required this.pubDate,
    this.downloaded = false,
  });

  factory RssFeedItem.fromJson(Map<String, dynamic> json) {
    return RssFeedItem(
      title: json['title']?.toString() ?? '',
      link: json['link']?.toString() ?? '',
      magnetOrTorrent: json['magnet_or_torrent']?.toString() ?? '',
      pubDate: json['pub_date']?.toString() ?? '',
      downloaded: json['downloaded'] == true,
    );
  }
}

class RssFeed {
  final String id;
  final String url;
  final String name;
  final bool enabled;
  final int lastCheckedUnix;
  final String? lastError;
  final List<RssFeedItem> items;

  const RssFeed({
    required this.id,
    required this.url,
    required this.name,
    this.enabled = true,
    this.lastCheckedUnix = 0,
    this.lastError,
    this.items = const [],
  });

  factory RssFeed.fromJson(Map<String, dynamic> json) {
    final rawItems = (json['items'] as List<dynamic>?) ?? const [];
    return RssFeed(
      id: json['id']?.toString() ?? '',
      url: json['url']?.toString() ?? '',
      name: json['name']?.toString() ?? '',
      enabled: json['enabled'] != false,
      lastCheckedUnix: (json['last_checked_unix'] as num?)?.toInt() ?? 0,
      lastError: json['last_error']?.toString(),
      items: rawItems
          .map((e) => RssFeedItem.fromJson(e as Map<String, dynamic>))
          .toList(),
    );
  }
}

class RssRule {
  final String id;
  final String name;
  final String? feedId;
  final String contains;
  final String regexPattern;
  final String notContains;
  final String category;
  final String downloadDir;
  final bool enabled;

  const RssRule({
    required this.id,
    required this.name,
    this.feedId,
    this.contains = '',
    this.regexPattern = '',
    this.notContains = '',
    this.category = '',
    this.downloadDir = '',
    this.enabled = true,
  });

  factory RssRule.fromJson(Map<String, dynamic> json) {
    return RssRule(
      id: json['id']?.toString() ?? '',
      name: json['name']?.toString() ?? '',
      feedId: json['feed_id']?.toString(),
      contains: json['contains']?.toString() ?? '',
      regexPattern: json['regex_pattern']?.toString() ?? '',
      notContains: json['not_contains']?.toString() ?? '',
      category: json['category']?.toString() ?? '',
      downloadDir: json['download_dir']?.toString() ?? '',
      enabled: json['enabled'] != false,
    );
  }
}

class RssState {
  final List<RssFeed> feeds;
  final List<RssRule> rules;

  const RssState({
    this.feeds = const [],
    this.rules = const [],
  });

  factory RssState.fromJson(Map<String, dynamic> json) {
    final feedsRaw = (json['feeds'] as List<dynamic>?) ?? const [];
    final rulesRaw = (json['rules'] as List<dynamic>?) ?? const [];
    return RssState(
      feeds: feedsRaw
          .map((e) => RssFeed.fromJson(e as Map<String, dynamic>))
          .toList(),
      rules: rulesRaw
          .map((e) => RssRule.fromJson(e as Map<String, dynamic>))
          .toList(),
    );
  }
}

class LogEntry {
  final int id;
  final int timestampMs;
  final String level;
  final String target;
  final String message;

  const LogEntry({
    required this.id,
    required this.timestampMs,
    required this.level,
    required this.target,
    required this.message,
  });

  factory LogEntry.fromJson(Map<String, dynamic> json) {
    return LogEntry(
      id: (json['id'] as num?)?.toInt() ?? 0,
      timestampMs: (json['timestamp_ms'] as num?)?.toInt() ?? 0,
      level: json['level']?.toString() ?? 'INFO',
      target: json['target']?.toString() ?? 'engine',
      message: json['message']?.toString() ?? '',
    );
  }
}

class NetworkInterfaceInfo {
  final String name;
  final String ip;
  final bool isUp;

  const NetworkInterfaceInfo({
    required this.name,
    required this.ip,
    required this.isUp,
  });

  factory NetworkInterfaceInfo.fromJson(Map<String, dynamic> json) {
    return NetworkInterfaceInfo(
      name: json['name']?.toString() ?? '',
      ip: json['ip']?.toString() ?? '',
      isUp: json['is_up'] != false,
    );
  }
}

class PortCheckResult {
  final int listenPort;
  final bool localBound;
  final String natStatus;
  final String bindInterface;
  final bool killswitchActive;
  final bool? externallyReachable;
  final String? externalIp;
  final String message;

  const PortCheckResult({
    required this.listenPort,
    required this.localBound,
    required this.natStatus,
    required this.bindInterface,
    required this.killswitchActive,
    this.externallyReachable,
    this.externalIp,
    required this.message,
  });

  factory PortCheckResult.fromJson(Map<String, dynamic> json) {
    return PortCheckResult(
      listenPort: (json['listen_port'] as num?)?.toInt() ?? 0,
      localBound: json['local_bound'] == true,
      natStatus: json['nat_status']?.toString() ?? '',
      bindInterface: json['bind_interface']?.toString() ?? '',
      killswitchActive: json['killswitch_active'] == true,
      externallyReachable: json['externally_reachable'] as bool?,
      externalIp: json['external_ip']?.toString(),
      message: json['message']?.toString() ?? '',
    );
  }
}

class UpdateCheckResult {
  final String currentVersion;
  final String latestVersion;
  final bool updateAvailable;
  final String downloadUrl;
  final String releaseNotes;
  final String checkedUrl;

  const UpdateCheckResult({
    required this.currentVersion,
    required this.latestVersion,
    required this.updateAvailable,
    required this.downloadUrl,
    required this.releaseNotes,
    required this.checkedUrl,
  });

  factory UpdateCheckResult.fromJson(Map<String, dynamic> json) {
    return UpdateCheckResult(
      currentVersion: json['current_version']?.toString() ?? '1.0.0',
      latestVersion: json['latest_version']?.toString() ?? '1.0.0',
      updateAvailable: json['update_available'] == true,
      downloadUrl: json['download_url']?.toString() ?? '',
      releaseNotes: json['release_notes']?.toString() ?? '',
      checkedUrl: json['checked_url']?.toString() ?? '',
    );
  }
}

class SearchProvider {
  final String id;
  final String name;
  final String kind; // archive_org | torznab | rss | json
  final String url;
  final String apiKey;
  final bool enabled;
  final bool builtin;

  const SearchProvider({
    required this.id,
    required this.name,
    required this.kind,
    required this.url,
    this.apiKey = '',
    this.enabled = true,
    this.builtin = false,
  });

  SearchProvider copyWith({
    String? id,
    String? name,
    String? kind,
    String? url,
    String? apiKey,
    bool? enabled,
    bool? builtin,
  }) {
    return SearchProvider(
      id: id ?? this.id,
      name: name ?? this.name,
      kind: kind ?? this.kind,
      url: url ?? this.url,
      apiKey: apiKey ?? this.apiKey,
      enabled: enabled ?? this.enabled,
      builtin: builtin ?? this.builtin,
    );
  }

  factory SearchProvider.fromJson(Map<String, dynamic> json) {
    return SearchProvider(
      id: json['id']?.toString() ?? '',
      name: json['name']?.toString() ?? '',
      kind: json['kind']?.toString() ?? 'torznab',
      url: json['url']?.toString() ?? '',
      apiKey: json['api_key']?.toString() ?? '',
      enabled: json['enabled'] != false,
      builtin: json['builtin'] == true,
    );
  }

  Map<String, dynamic> toJson() => {
        'id': id,
        'name': name,
        'kind': kind,
        'url': url,
        'api_key': apiKey,
        'enabled': enabled,
        'builtin': builtin,
      };
}

class SearchResultItem {
  final String title;
  final String magnetOrTorrent;
  final String infoHash;
  final int sizeBytes;
  final int seeders;
  final int leechers;
  final String providerId;
  final String providerName;
  final String category;
  final String pubDate;
  final String detailsUrl;

  const SearchResultItem({
    required this.title,
    required this.magnetOrTorrent,
    this.infoHash = '',
    this.sizeBytes = 0,
    this.seeders = 0,
    this.leechers = 0,
    required this.providerId,
    required this.providerName,
    this.category = '',
    this.pubDate = '',
    this.detailsUrl = '',
  });

  factory SearchResultItem.fromJson(Map<String, dynamic> json) {
    return SearchResultItem(
      title: json['title']?.toString() ?? '',
      magnetOrTorrent: json['magnet_or_torrent']?.toString() ?? '',
      infoHash: json['info_hash']?.toString() ?? '',
      sizeBytes: (json['size_bytes'] as num?)?.toInt() ?? 0,
      seeders: (json['seeders'] as num?)?.toInt() ?? 0,
      leechers: (json['leechers'] as num?)?.toInt() ?? 0,
      providerId: json['provider_id']?.toString() ?? '',
      providerName: json['provider_name']?.toString() ?? '',
      category: json['category']?.toString() ?? '',
      pubDate: json['pub_date']?.toString() ?? '',
      detailsUrl: json['details_url']?.toString() ?? '',
    );
  }
}

class SearchProviderError {
  final String providerId;
  final String providerName;
  final String error;

  const SearchProviderError({
    required this.providerId,
    required this.providerName,
    required this.error,
  });

  factory SearchProviderError.fromJson(Map<String, dynamic> json) {
    return SearchProviderError(
      providerId: json['provider_id']?.toString() ?? '',
      providerName: json['provider_name']?.toString() ?? '',
      error: json['error']?.toString() ?? '',
    );
  }
}

class SearchResponse {
  final String query;
  final List<SearchResultItem> results;
  final List<SearchProviderError> errors;
  final int elapsedMs;

  const SearchResponse({
    this.query = '',
    this.results = const [],
    this.errors = const [],
    this.elapsedMs = 0,
  });

  factory SearchResponse.fromJson(Map<String, dynamic> json) {
    final resRaw = (json['results'] as List<dynamic>?) ?? const [];
    final errRaw = (json['errors'] as List<dynamic>?) ?? const [];
    return SearchResponse(
      query: json['query']?.toString() ?? '',
      results: resRaw
          .map((e) => SearchResultItem.fromJson(e as Map<String, dynamic>))
          .toList(),
      errors: errRaw
          .map((e) => SearchProviderError.fromJson(e as Map<String, dynamic>))
          .toList(),
      elapsedMs: (json['elapsed_ms'] as num?)?.toInt() ?? 0,
    );
  }
}

class TestProviderResult {
  final bool ok;
  final String message;
  final int latencyMs;

  const TestProviderResult({
    required this.ok,
    required this.message,
    this.latencyMs = 0,
  });

  factory TestProviderResult.fromJson(Map<String, dynamic> json) {
    return TestProviderResult(
      ok: json['ok'] == true,
      message: json['message']?.toString() ?? '',
      latencyMs: (json['latency_ms'] as num?)?.toInt() ?? 0,
    );
  }
}

class CreateTorrentResult {
  final String outputPath;
  final String infoHash;
  final String name;
  final int pieceCount;
  final int pieceLength;
  final int totalBytes;

  const CreateTorrentResult({
    required this.outputPath,
    required this.infoHash,
    required this.name,
    required this.pieceCount,
    required this.pieceLength,
    required this.totalBytes,
  });

  factory CreateTorrentResult.fromJson(Map<String, dynamic> json) {
    return CreateTorrentResult(
      outputPath: json['output_path']?.toString() ?? '',
      infoHash: json['info_hash']?.toString() ?? '',
      name: json['name']?.toString() ?? '',
      pieceCount: (json['piece_count'] as num?)?.toInt() ?? 0,
      pieceLength: (json['piece_length'] as num?)?.toInt() ?? 0,
      totalBytes: (json['total_bytes'] as num?)?.toInt() ?? 0,
    );
  }
}

class EngineConfig {
  final String downloadDir;
  final int listenPort;
  final int maxPeersPerTorrent;
  final int maxDownloadKbps;
  final int maxUploadKbps;
  final bool enableDht;
  final bool enablePex;
  final bool enableWebseeds;
  final bool tcpOnlyPriority;
  final bool preallocateFiles;
  final bool enableUpnp;
  final bool enableMse;
  final bool enableUtp;
  final bool enableLpd;
  final bool schedulerEnabled;
  final int schedulerStartHour;
  final int schedulerEndHour;
  final int schedulerDlKbps;
  final int schedulerUlKbps;
  final bool enableIpFilter;
  final String ipBlocklistText;
  final bool enablePublicTrackers;
  final int maxActiveDownloads;
  final int maxActiveSeeds;
  final bool requireEncryption;
  final String bindInterface;
  final String apiAuthToken;
  final String updateCheckUrl;
  final String incompleteDir;
  final String onCompleteAction;
  final int writeCacheMb;

  const EngineConfig({
    required this.downloadDir,
    required this.listenPort,
    required this.maxPeersPerTorrent,
    required this.maxDownloadKbps,
    required this.maxUploadKbps,
    required this.enableDht,
    required this.enablePex,
    required this.enableWebseeds,
    required this.tcpOnlyPriority,
    required this.preallocateFiles,
    required this.enableUpnp,
    required this.enableMse,
    required this.enableUtp,
    required this.enableLpd,
    required this.schedulerEnabled,
    required this.schedulerStartHour,
    required this.schedulerEndHour,
    required this.schedulerDlKbps,
    required this.schedulerUlKbps,
    required this.enableIpFilter,
    required this.ipBlocklistText,
    this.enablePublicTrackers = true,
    this.maxActiveDownloads = 5,
    this.maxActiveSeeds = 5,
    this.requireEncryption = false,
    this.bindInterface = '',
    this.apiAuthToken = '',
    this.updateCheckUrl = '',
    this.incompleteDir = '',
    this.onCompleteAction = 'none',
    this.writeCacheMb = 128,
  });

  EngineConfig copyWith({
    String? downloadDir,
    int? listenPort,
    int? maxPeersPerTorrent,
    int? maxDownloadKbps,
    int? maxUploadKbps,
    bool? enableDht,
    bool? enablePex,
    bool? enableWebseeds,
    bool? tcpOnlyPriority,
    bool? preallocateFiles,
    bool? enableUpnp,
    bool? enableMse,
    bool? enableUtp,
    bool? enableLpd,
    bool? schedulerEnabled,
    int? schedulerStartHour,
    int? schedulerEndHour,
    int? schedulerDlKbps,
    int? schedulerUlKbps,
    bool? enableIpFilter,
    String? ipBlocklistText,
    bool? enablePublicTrackers,
    int? maxActiveDownloads,
    int? maxActiveSeeds,
    bool? requireEncryption,
    String? bindInterface,
    String? apiAuthToken,
    String? updateCheckUrl,
    String? incompleteDir,
    String? onCompleteAction,
    int? writeCacheMb,
  }) {
    return EngineConfig(
      downloadDir: downloadDir ?? this.downloadDir,
      listenPort: listenPort ?? this.listenPort,
      maxPeersPerTorrent: maxPeersPerTorrent ?? this.maxPeersPerTorrent,
      maxDownloadKbps: maxDownloadKbps ?? this.maxDownloadKbps,
      maxUploadKbps: maxUploadKbps ?? this.maxUploadKbps,
      enableDht: enableDht ?? this.enableDht,
      enablePex: enablePex ?? this.enablePex,
      enableWebseeds: enableWebseeds ?? this.enableWebseeds,
      tcpOnlyPriority: tcpOnlyPriority ?? this.tcpOnlyPriority,
      preallocateFiles: preallocateFiles ?? this.preallocateFiles,
      enableUpnp: enableUpnp ?? this.enableUpnp,
      enableMse: enableMse ?? this.enableMse,
      enableUtp: enableUtp ?? this.enableUtp,
      enableLpd: enableLpd ?? this.enableLpd,
      schedulerEnabled: schedulerEnabled ?? this.schedulerEnabled,
      schedulerStartHour: schedulerStartHour ?? this.schedulerStartHour,
      schedulerEndHour: schedulerEndHour ?? this.schedulerEndHour,
      schedulerDlKbps: schedulerDlKbps ?? this.schedulerDlKbps,
      schedulerUlKbps: schedulerUlKbps ?? this.schedulerUlKbps,
      enableIpFilter: enableIpFilter ?? this.enableIpFilter,
      ipBlocklistText: ipBlocklistText ?? this.ipBlocklistText,
      enablePublicTrackers: enablePublicTrackers ?? this.enablePublicTrackers,
      maxActiveDownloads: maxActiveDownloads ?? this.maxActiveDownloads,
      maxActiveSeeds: maxActiveSeeds ?? this.maxActiveSeeds,
      requireEncryption: requireEncryption ?? this.requireEncryption,
      bindInterface: bindInterface ?? this.bindInterface,
      apiAuthToken: apiAuthToken ?? this.apiAuthToken,
      updateCheckUrl: updateCheckUrl ?? this.updateCheckUrl,
      incompleteDir: incompleteDir ?? this.incompleteDir,
      onCompleteAction: onCompleteAction ?? this.onCompleteAction,
      writeCacheMb: writeCacheMb ?? this.writeCacheMb,
    );
  }

  factory EngineConfig.fromJson(Map<String, dynamic> json) {
    return EngineConfig(
      downloadDir: json['download_dir']?.toString() ?? '',
      listenPort: (json['listen_port'] as num?)?.toInt() ?? 51413,
      maxPeersPerTorrent:
          (json['max_peers_per_torrent'] as num?)?.toInt() ?? 400,
      maxDownloadKbps: (json['max_download_kbps'] as num?)?.toInt() ?? 0,
      maxUploadKbps: (json['max_upload_kbps'] as num?)?.toInt() ?? 0,
      enableDht: json['enable_dht'] != false,
      enablePex: json['enable_pex'] != false,
      enableWebseeds: json['enable_webseeds'] != false,
      tcpOnlyPriority: json['tcp_only_priority'] != false,
      preallocateFiles: json['preallocate_files'] != false,
      enableUpnp: json['enable_upnp'] != false,
      enableMse: json['enable_mse'] != false,
      enableUtp: json['enable_utp'] != false,
      enableLpd: json['enable_lpd'] != false,
      schedulerEnabled: json['scheduler_enabled'] == true,
      schedulerStartHour:
          (json['scheduler_start_hour'] as num?)?.toInt() ?? 8,
      schedulerEndHour: (json['scheduler_end_hour'] as num?)?.toInt() ?? 22,
      schedulerDlKbps: (json['scheduler_dl_kbps'] as num?)?.toInt() ?? 0,
      schedulerUlKbps: (json['scheduler_ul_kbps'] as num?)?.toInt() ?? 0,
      enableIpFilter: json['enable_ip_filter'] == true,
      ipBlocklistText: json['ip_blocklist_text']?.toString() ?? '',
      enablePublicTrackers: json['enable_public_trackers'] != false,
      maxActiveDownloads:
          (json['max_active_downloads'] as num?)?.toInt() ?? 5,
      maxActiveSeeds: (json['max_active_seeds'] as num?)?.toInt() ?? 5,
      requireEncryption: json['require_encryption'] == true,
      bindInterface: json['bind_interface']?.toString() ?? '',
      apiAuthToken: json['api_auth_token']?.toString() ?? '',
      updateCheckUrl: json['update_check_url']?.toString() ?? '',
      incompleteDir: json['incomplete_dir']?.toString() ?? '',
      onCompleteAction: json['on_complete_action']?.toString() ?? 'none',
      writeCacheMb: (json['write_cache_mb'] as num?)?.toInt() ?? 128,
    );
  }

  Map<String, dynamic> toJson() => {
        'download_dir': downloadDir,
        'listen_port': listenPort,
        'max_peers_per_torrent': maxPeersPerTorrent,
        'max_download_kbps': maxDownloadKbps,
        'max_upload_kbps': maxUploadKbps,
        'enable_dht': enableDht,
        'enable_pex': enablePex,
        'enable_webseeds': enableWebseeds,
        'tcp_only_priority': tcpOnlyPriority,
        'preallocate_files': preallocateFiles,
        'enable_upnp': enableUpnp,
        'enable_mse': enableMse,
        'enable_utp': enableUtp,
        'enable_lpd': enableLpd,
        'scheduler_enabled': schedulerEnabled,
        'scheduler_start_hour': schedulerStartHour,
        'scheduler_end_hour': schedulerEndHour,
        'scheduler_dl_kbps': schedulerDlKbps,
        'scheduler_ul_kbps': schedulerUlKbps,
        'enable_ip_filter': enableIpFilter,
        'ip_blocklist_text': ipBlocklistText,
        'enable_public_trackers': enablePublicTrackers,
        'max_active_downloads': maxActiveDownloads,
        'max_active_seeds': maxActiveSeeds,
        'require_encryption': requireEncryption,
        'bind_interface': bindInterface,
        'api_auth_token': apiAuthToken,
        'update_check_url': updateCheckUrl,
        'incomplete_dir': incompleteDir,
        'on_complete_action': onCompleteAction,
        'write_cache_mb': writeCacheMb,
      };
}

class DetectedIndexer {
  final String name;
  final String kind;
  final String url;
  final int port;
  final bool reachable;
  final String hint;

  const DetectedIndexer({
    required this.name,
    required this.kind,
    required this.url,
    required this.port,
    required this.reachable,
    this.hint = '',
  });

  factory DetectedIndexer.fromJson(Map<String, dynamic> json) {
    return DetectedIndexer(
      name: json['name']?.toString() ?? '',
      kind: json['kind']?.toString() ?? 'torznab',
      url: json['url']?.toString() ?? '',
      port: (json['port'] as num?)?.toInt() ?? 0,
      reachable: json['reachable'] == true,
      hint: json['hint']?.toString() ?? '',
    );
  }
}

class ImportProvidersResult {
  final int imported;
  final List<SearchProvider> providers;

  const ImportProvidersResult({
    this.imported = 0,
    this.providers = const [],
  });

  factory ImportProvidersResult.fromJson(Map<String, dynamic> json) {
    return ImportProvidersResult(
      imported: (json['imported'] as num?)?.toInt() ?? 0,
      providers: (json['providers'] as List<dynamic>? ?? const [])
          .whereType<Map<String, dynamic>>()
          .map(SearchProvider.fromJson)
          .toList(),
    );
  }
}
