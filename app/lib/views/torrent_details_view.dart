import 'package:fl_chart/fl_chart.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../models.dart';
import '../state/app_controller.dart';
import '../theme.dart';
import '../widgets/common_widgets.dart';
import '../widgets/dialogs.dart';
import '../widgets/file_tree_widget.dart';
import '../widgets/piece_map_card.dart';

class TorrentDetailsView extends StatefulWidget {
  final AppController controller;
  final TorrentSummary summary;
  final TorrentDetails? details;

  const TorrentDetailsView({
    super.key,
    required this.controller,
    required this.summary,
    required this.details,
  });

  @override
  State<TorrentDetailsView> createState() => _TorrentDetailsViewState();
}

class _TorrentDetailsViewState extends State<TorrentDetailsView> {
  final TextEditingController _dlLimitCtrl = TextEditingController();
  final TextEditingController _ulLimitCtrl = TextEditingController();
  final TextEditingController _ratioCtrl = TextEditingController();
  final TextEditingController _seedTimeCtrl = TextEditingController();
  final TextEditingController _trackerUrlCtrl = TextEditingController();

  String _loadedId = '';
  bool _superSeeding = false;
  bool _sequential = false;
  bool _savingLimits = false;

  @override
  void initState() {
    super.initState();
    _syncFromSummary(force: true);
  }

  @override
  void didUpdateWidget(covariant TorrentDetailsView oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.summary.id != widget.summary.id) {
      _syncFromSummary(force: true);
    }
  }

  void _syncFromSummary({bool force = false}) {
    final s = widget.summary;
    if (force || _loadedId != s.id) {
      _loadedId = s.id;
      _dlLimitCtrl.text = s.maxDownloadKbps > 0 ? '${s.maxDownloadKbps}' : '';
      _ulLimitCtrl.text = s.maxUploadKbps > 0 ? '${s.maxUploadKbps}' : '';
      _ratioCtrl.text =
          (s.ratioLimit != null && s.ratioLimit! > 0) ? '${s.ratioLimit}' : '';
      _seedTimeCtrl.text =
          (s.seedingTimeLimitMins != null && s.seedingTimeLimitMins! > 0)
              ? '${s.seedingTimeLimitMins}'
              : '';
      _superSeeding = s.superSeeding;
      _sequential = s.sequential;
    }
  }

  @override
  void dispose() {
    _dlLimitCtrl.dispose();
    _ulLimitCtrl.dispose();
    _ratioCtrl.dispose();
    _seedTimeCtrl.dispose();
    _trackerUrlCtrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final s = widget.summary;
    final d = widget.details;
    final l = widget.controller.l10n;

    return Container(
      decoration: BoxDecoration(
        color: kSurfaceColor,
        borderRadius: BorderRadius.circular(18),
        border: Border.all(color: kBorderColor),
      ),
      child: DefaultTabController(
        length: 4,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 14, 12, 8),
              child: Row(
                children: [
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          s.name,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(
                            color: kTextPrimary,
                            fontSize: 15,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                        const SizedBox(height: 2),
                        Text(
                          '${l.statusLabel(s.state)} • ${(s.progress * 100).toStringAsFixed(1)}% • #${s.queuePosition}',
                          style: const TextStyle(
                            color: kTextSecondary,
                            fontSize: 12,
                          ),
                        ),
                      ],
                    ),
                  ),
                  IconButton(
                    tooltip: l.openFolderExplorer,
                    onPressed: () => widget.controller.openTorrentFolder(s),
                    icon: const Icon(Icons.folder_open_rounded,
                        size: 19, color: kAccentGlow),
                  ),
                  IconButton(
                    tooltip: l.forceRecheck,
                    onPressed: () async {
                      await widget.controller.daemon.forceRecheck(s.id);
                      await widget.controller.refreshSelectedDetails();
                    },
                    icon: const Icon(Icons.fact_check_outlined,
                        size: 19, color: kAccentGlow),
                  ),
                  IconButton(
                    tooltip: l.moveStorage,
                    onPressed: () =>
                        showMoveStorageDialog(context, widget.controller, s),
                    icon: const Icon(Icons.drive_file_move_outlined,
                        size: 19, color: kAccentGlow),
                  ),
                  IconButton(
                    tooltip: l.tr('Zamknij panel', 'Close panel'),
                    onPressed: () => widget.controller.openDetails(null),
                    icon: const Icon(Icons.close_rounded,
                        size: 19, color: kTextSecondary),
                  ),
                ],
              ),
            ),
            TabBar(
              isScrollable: true,
              tabAlignment: TabAlignment.start,
              indicatorColor: kPrimaryColor,
              labelColor: kTextPrimary,
              unselectedLabelColor: kTextSecondary,
              dividerColor: kBorderColor,
              tabs: [
                Tab(text: l.tabOverview),
                Tab(text: l.tabFiles),
                Tab(text: l.tabQueueLimits),
                Tab(text: l.tabTrackersPeers),
              ],
            ),
            Expanded(
              child: TabBarView(
                children: [
                  _buildOverviewTab(s, d),
                  Padding(
                    padding: const EdgeInsets.all(14),
                    child: FileTreeWidget(
                      files: d?.files ?? const [],
                      l10n: l,
                      onPrioritiesChanged: (priorities) async {
                        await widget.controller.daemon.updateTorrentOptions(
                          s.id,
                          filePriorities: priorities,
                        );
                        await widget.controller.refreshSelectedDetails();
                      },
                    ),
                  ),
                  _buildQueueLimitsTab(s),
                  _buildTrackersPeersTab(s, d),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildOverviewTab(TorrentSummary s, TorrentDetails? d) {
    final l = widget.controller.l10n;
    final history = d?.speedHistory ?? const <SpeedPoint>[];
    final maxRawBps = history.fold<int>(
      1024,
      (acc, pt) => acc > pt.downloadBps
          ? (acc > pt.uploadBps ? acc : pt.uploadBps)
          : (pt.downloadBps > pt.uploadBps ? pt.downloadBps : pt.uploadBps),
    );
    final useKb = maxRawBps < 1024 * 1024;
    final div = useKb ? 1024.0 : 1024.0 * 1024.0;
    final unit = useKb ? 'KB/s' : 'MB/s';
    final topY = ((maxRawBps / div) * 1.25).clamp(useKb ? 10.0 : 1.0, 999999.0);

    final dlSpots = <FlSpot>[];
    final ulSpots = <FlSpot>[];
    for (var i = 0; i < history.length; i++) {
      dlSpots.add(FlSpot(i.toDouble(), history[i].downloadBps / div));
      ulSpots.add(FlSpot(i.toDouble(), history[i].uploadBps / div));
    }

    return ListView(
      padding: const EdgeInsets.all(14),
      children: [
        Container(
          padding: const EdgeInsets.all(14),
          decoration: BoxDecoration(
            color: kBackgroundColor,
            borderRadius: BorderRadius.circular(16),
            border: Border.all(color: kBorderColor),
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                mainAxisAlignment: MainAxisAlignment.spaceBetween,
                children: [
                  Text(
                    l.tr('Wykres prędkości ($unit)', 'Speed chart ($unit)'),
                    style: const TextStyle(
                      color: kTextSecondary,
                      fontSize: 12.5,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  Text(
                    '↓ ${formatSpeed(s.downloadBps)}  •  ↑ ${formatSpeed(s.uploadBps)}',
                    style: const TextStyle(
                      color: kAccentGlow,
                      fontSize: 12,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 12),
              SizedBox(
                height: 150,
                child: LineChart(
                  LineChartData(
                    minY: 0,
                    maxY: topY,
                    gridData: FlGridData(
                      show: true,
                      drawVerticalLine: false,
                      getDrawingHorizontalLine: (_) => const FlLine(
                        color: kBorderColor,
                        strokeWidth: 0.7,
                      ),
                    ),
                    titlesData: FlTitlesData(
                      topTitles: const AxisTitles(
                        sideTitles: SideTitles(showTitles: false),
                      ),
                      rightTitles: const AxisTitles(
                        sideTitles: SideTitles(showTitles: false),
                      ),
                      bottomTitles: const AxisTitles(
                        sideTitles: SideTitles(showTitles: false),
                      ),
                      leftTitles: AxisTitles(
                        sideTitles: SideTitles(
                          showTitles: true,
                          reservedSize: 52,
                          interval: (topY / 4).clamp(0.2, 500000),
                          getTitlesWidget: (val, _) => Text(
                            useKb
                                ? '${val.toStringAsFixed(0)} $unit'
                                : '${val.toStringAsFixed(1)} $unit',
                            style: const TextStyle(
                              color: kTextSecondary,
                              fontSize: 10,
                            ),
                          ),
                        ),
                      ),
                    ),
                    borderData: FlBorderData(show: false),
                    lineBarsData: [
                      LineChartBarData(
                        spots: dlSpots.isEmpty ? const [FlSpot(0, 0)] : dlSpots,
                        isCurved: true,
                        preventCurveOverShooting: true,
                        color: kPrimaryColor,
                        barWidth: 2.8,
                        dotData: const FlDotData(show: false),
                        belowBarData: BarAreaData(
                          show: true,
                          gradient: LinearGradient(
                            colors: [
                              kPrimaryColor.withValues(alpha: 0.28),
                              Colors.transparent,
                            ],
                            begin: Alignment.topCenter,
                            end: Alignment.bottomCenter,
                          ),
                        ),
                      ),
                      LineChartBarData(
                        spots: ulSpots.isEmpty ? const [FlSpot(0, 0)] : ulSpots,
                        isCurved: true,
                        preventCurveOverShooting: true,
                        color: Colors.greenAccent,
                        barWidth: 2.0,
                        dotData: const FlDotData(show: false),
                      ),
                    ],
                  ),
                ),
              ),
            ],
          ),
        ),
        if (d != null && d.pieceStates.isNotEmpty) ...[
          const SizedBox(height: 12),
          PieceMapCard(details: d, l10n: l),
        ],
        const SizedBox(height: 12),
        NavySectionCard(
          color: kBackgroundColor,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              _kvRow(l.tr('Folder zapisu', 'Save path'), s.downloadDir),
              const SizedBox(height: 6),
              _kvRow(
                l.tr('Szczyt pobierania', 'Peak download'),
                formatSpeed(s.peakDownloadBps),
              ),
              const SizedBox(height: 6),
              _kvRow(
                l.tr('Wysłano / Ratio', 'Uploaded / Ratio'),
                '${formatBytes(s.uploadedBytes)} (${s.ratio.toStringAsFixed(2)})',
              ),
              const SizedBox(height: 6),
              _kvRow(
                l.tr('Kolejka dysku / żądania', 'Disk queue / in-flight'),
                '${s.diskQueueDepth} / ${s.inFlightRequests}',
              ),
              if (d != null && d.magnetUri.isNotEmpty) ...[
                const SizedBox(height: 10),
                OutlinedButton.icon(
                  style: OutlinedButton.styleFrom(
                    foregroundColor: kAccentGlow,
                    side: const BorderSide(color: kBorderColor),
                  ),
                  onPressed: () {
                    Clipboard.setData(ClipboardData(text: d.magnetUri));
                    ScaffoldMessenger.of(context).showSnackBar(
                      SnackBar(
                        content: Text(l.tr(
                          'Skopiowano link magnet do schowka.',
                          'Magnet link copied to clipboard.',
                        )),
                      ),
                    );
                  },
                  icon: const Icon(Icons.copy_rounded, size: 16),
                  label: Text(l.tr('Kopiuj link magnet', 'Copy magnet link')),
                ),
              ],
            ],
          ),
        ),
      ],
    );
  }

  Widget _buildQueueLimitsTab(TorrentSummary s) {
    final l = widget.controller.l10n;

    return ListView(
      padding: const EdgeInsets.all(14),
      children: [
        NavySectionCard(
          color: kBackgroundColor,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                '${l.tr('Pozycja w kolejce', 'Queue position')}: #${s.queuePosition}',
                style: const TextStyle(
                  color: kTextPrimary,
                  fontSize: 14,
                  fontWeight: FontWeight.w700,
                ),
              ),
              const SizedBox(height: 10),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  _queueActionBtn(
                    l.tr('Pobierz jako następne', 'Download next'),
                    Icons.bolt_rounded,
                    () => widget.controller.runQueueAction(s.id, 'next'),
                  ),
                  _queueActionBtn(
                    l.tr('Na początek', 'Top'),
                    Icons.vertical_align_top_rounded,
                    () => widget.controller.runQueueAction(s.id, 'top'),
                  ),
                  _queueActionBtn(
                    l.tr('W górę', 'Up'),
                    Icons.arrow_upward_rounded,
                    () => widget.controller.runQueueAction(s.id, 'up'),
                  ),
                  _queueActionBtn(
                    l.tr('W dół', 'Down'),
                    Icons.arrow_downward_rounded,
                    () => widget.controller.runQueueAction(s.id, 'down'),
                  ),
                  _queueActionBtn(
                    l.tr('Na koniec', 'Bottom'),
                    Icons.vertical_align_bottom_rounded,
                    () => widget.controller.runQueueAction(s.id, 'bottom'),
                  ),
                ],
              ),
            ],
          ),
        ),
        const SizedBox(height: 12),
        NavySectionCard(
          color: kBackgroundColor,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text(
                l.tr('Limity i udostępnianie dla tego torrenta',
                    'Per-torrent limits & seeding'),
                style: const TextStyle(
                  color: kTextPrimary,
                  fontSize: 14,
                  fontWeight: FontWeight.w700,
                ),
              ),
              const SizedBox(height: 12),
              Row(
                children: [
                  Expanded(
                    child: TextField(
                      controller: _dlLimitCtrl,
                      keyboardType: TextInputType.number,
                      style:
                          const TextStyle(color: kTextPrimary, fontSize: 13),
                      decoration: navyInputDecoration(
                        hintText: '0 = bez limitu',
                        labelText: l.tr('Limit pobierania (KB/s)',
                            'Download limit (KB/s)'),
                      ),
                    ),
                  ),
                  const SizedBox(width: 10),
                  Expanded(
                    child: TextField(
                      controller: _ulLimitCtrl,
                      keyboardType: TextInputType.number,
                      style:
                          const TextStyle(color: kTextPrimary, fontSize: 13),
                      decoration: navyInputDecoration(
                        hintText: '0 = bez limitu',
                        labelText: l.tr('Limit wysyłania (KB/s)',
                            'Upload limit (KB/s)'),
                      ),
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 10),
              Row(
                children: [
                  Expanded(
                    child: TextField(
                      controller: _ratioCtrl,
                      keyboardType: const TextInputType.numberWithOptions(
                        decimal: true,
                      ),
                      style:
                          const TextStyle(color: kTextPrimary, fontSize: 13),
                      decoration: navyInputDecoration(
                        hintText: l.tr('np. 2.0 (puste = bez)',
                            'e.g. 2.0 (empty = none)'),
                        labelText: l.tr('Docelowe ratio (auto-stop)',
                            'Target ratio (auto-stop)'),
                      ),
                    ),
                  ),
                  const SizedBox(width: 10),
                  Expanded(
                    child: TextField(
                      controller: _seedTimeCtrl,
                      keyboardType: TextInputType.number,
                      style:
                          const TextStyle(color: kTextPrimary, fontSize: 13),
                      decoration: navyInputDecoration(
                        hintText: l.tr('np. 120 min', 'e.g. 120 min'),
                        labelText: l.tr('Limit czasu seedowania (min)',
                            'Seeding time limit (min)'),
                      ),
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 8),
              SwitchListTile(
                contentPadding: EdgeInsets.zero,
                activeThumbColor: kPrimaryColor,
                value: _superSeeding,
                onChanged: (v) => setState(() => _superSeeding = v),
                title: Text(
                  l.tr('Super-seeding (tryb pierwotnego udostępniania)',
                      'Super-seeding mode (BEP 16)'),
                  style: const TextStyle(color: kTextPrimary, fontSize: 13),
                ),
              ),
              SwitchListTile(
                contentPadding: EdgeInsets.zero,
                activeThumbColor: kPrimaryColor,
                value: _sequential,
                onChanged: (v) => setState(() => _sequential = v),
                title: Text(
                  l.tr('Pobieranie sekwencyjne (od początku do końca)',
                      'Sequential download'),
                  style: const TextStyle(color: kTextPrimary, fontSize: 13),
                ),
              ),
              const SizedBox(height: 10),
              ElevatedButton(
                style: ElevatedButton.styleFrom(
                  backgroundColor: kPrimaryColor,
                  foregroundColor: Colors.white,
                  shape: RoundedRectangleBorder(
                    borderRadius: BorderRadius.circular(12),
                  ),
                ),
                onPressed: _savingLimits
                    ? null
                    : () async {
                        setState(() => _savingLimits = true);
                        try {
                          final dl = int.tryParse(_dlLimitCtrl.text.trim()) ?? 0;
                          final ul = int.tryParse(_ulLimitCtrl.text.trim()) ?? 0;
                          final ratio = double.tryParse(
                                _ratioCtrl.text.trim().replaceAll(',', '.'),
                              ) ??
                              0.0;
                          final mins =
                              int.tryParse(_seedTimeCtrl.text.trim()) ?? 0;
                          await widget.controller.daemon.updateTorrentOptions(
                            s.id,
                            maxDownloadKbps: dl,
                            maxUploadKbps: ul,
                            ratioLimit: ratio,
                            seedingTimeLimitMins: mins,
                            superSeeding: _superSeeding,
                            sequential: _sequential,
                          );
                          await widget.controller.refreshSelectedDetails();
                          if (mounted) {
                            ScaffoldMessenger.of(context).showSnackBar(
                              SnackBar(
                                content: Text(l.tr(
                                  'Zapisano limity dla ${s.name}.',
                                  'Saved limits for ${s.name}.',
                                )),
                              ),
                            );
                          }
                        } catch (e) {
                          if (mounted) {
                            ScaffoldMessenger.of(context).showSnackBar(
                              SnackBar(
                                content: Text(e
                                    .toString()
                                    .replaceFirst('Exception: ', '')),
                              ),
                            );
                          }
                        } finally {
                          if (mounted) setState(() => _savingLimits = false);
                        }
                      },
                child: Text(l.tr('Zastosuj limity', 'Apply limits')),
              ),
            ],
          ),
        ),
      ],
    );
  }

  Widget _buildTrackersPeersTab(TorrentSummary s, TorrentDetails? d) {
    final l = widget.controller.l10n;
    final trackers = d?.trackers ?? const <TrackerDetail>[];
    final peers = d?.peers ?? const <PeerDetail>[];

    return ListView(
      padding: const EdgeInsets.all(14),
      children: [
        Row(
          children: [
            Expanded(
              child: TextField(
                controller: _trackerUrlCtrl,
                style: const TextStyle(color: kTextPrimary, fontSize: 12.5),
                decoration: navyInputDecoration(
                  hintText: 'udp://tracker.opentrackr.org:1337/announce',
                ),
              ),
            ),
            const SizedBox(width: 8),
            ElevatedButton(
              style: ElevatedButton.styleFrom(
                backgroundColor: kSurfaceActive,
                foregroundColor: kTextPrimary,
              ),
              onPressed: () async {
                final url = _trackerUrlCtrl.text.trim();
                if (url.isEmpty) return;
                try {
                  await widget.controller.daemon.addTracker(s.id, url);
                  _trackerUrlCtrl.clear();
                  await widget.controller.refreshSelectedDetails();
                } catch (e) {
                  if (mounted) {
                    ScaffoldMessenger.of(context).showSnackBar(
                      SnackBar(
                        content: Text(
                            e.toString().replaceFirst('Exception: ', '')),
                      ),
                    );
                  }
                }
              },
              child: Text(l.tr('Dodaj', 'Add')),
            ),
            const SizedBox(width: 8),
            IconButton(
              tooltip: l.tr('Odśwież trackery i scrape', 'Refresh trackers'),
              onPressed: () =>
                  widget.controller.daemon.reannounceTorrent(s.id),
              icon: const Icon(Icons.refresh_rounded, color: kAccentGlow),
            ),
          ],
        ),
        const SizedBox(height: 12),
        for (final tr in trackers) ...[
          Container(
            margin: const EdgeInsets.only(bottom: 8),
            padding: const EdgeInsets.all(10),
            decoration: BoxDecoration(
              color: kBackgroundColor,
              borderRadius: BorderRadius.circular(12),
              border: Border.all(color: kBorderColor),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  tr.url,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(
                    color: kTextPrimary,
                    fontSize: 12.5,
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(height: 4),
                Text(
                  '${tr.kind} • ${tr.status} • S:${tr.seeders} P:${tr.leechers} • ${l.tr('Pobrań', 'Done')}: ${tr.completedDownloads}',
                  style: const TextStyle(color: kTextSecondary, fontSize: 11.5),
                ),
              ],
            ),
          ),
        ],
        const SizedBox(height: 8),
        Text(
          '${l.tr('Aktywni peerzy', 'Active peers')} (${peers.length})',
          style: const TextStyle(
            color: kAccentGlow,
            fontSize: 13,
            fontWeight: FontWeight.w700,
          ),
        ),
        const SizedBox(height: 8),
        for (final p in peers) ...[
          Container(
            margin: const EdgeInsets.only(bottom: 6),
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 8),
            decoration: BoxDecoration(
              color: kBackgroundColor,
              borderRadius: BorderRadius.circular(10),
              border: Border.all(color: kBorderColor),
            ),
            child: Row(
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        '${p.addr} (${p.source})',
                        style: const TextStyle(
                          color: kTextPrimary,
                          fontSize: 12,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      Text(
                        '${p.client} • ${(p.progress * 100).toStringAsFixed(0)}% • RTT ${p.rttMs} ms • okno ${p.inFlight}/${p.pipelineLimit}',
                        style: const TextStyle(
                          color: kTextSecondary,
                          fontSize: 11,
                        ),
                      ),
                    ],
                  ),
                ),
                Text(
                  '↓ ${formatSpeed(p.downloadBps)}\n↑ ${formatSpeed(p.uploadBps)}',
                  textAlign: TextAlign.right,
                  style: const TextStyle(color: kAccentGlow, fontSize: 11),
                ),
              ],
            ),
          ),
        ],
      ],
    );
  }

  Widget _queueActionBtn(String label, IconData icon, VoidCallback onTap) {
    return OutlinedButton.icon(
      style: OutlinedButton.styleFrom(
        foregroundColor: kTextPrimary,
        side: const BorderSide(color: kBorderColor),
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
      ),
      onPressed: onTap,
      icon: Icon(icon, size: 16, color: kAccentGlow),
      label: Text(label, style: const TextStyle(fontSize: 12)),
    );
  }

  Widget _kvRow(String label, String value) {
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        SizedBox(
          width: 155,
          child: Text(
            label,
            style: const TextStyle(color: kTextSecondary, fontSize: 12),
          ),
        ),
        Expanded(
          child: Text(
            value,
            style: const TextStyle(
              color: kTextPrimary,
              fontSize: 12,
              fontWeight: FontWeight.w600,
            ),
          ),
        ),
      ],
    );
  }
}
