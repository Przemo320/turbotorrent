import 'package:file_picker/file_picker.dart';
import 'package:flutter/material.dart';

import '../state/app_controller.dart';
import '../theme.dart';
import '../widgets/common_widgets.dart';

class DiagnosticsView extends StatefulWidget {
  final AppController controller;

  const DiagnosticsView({super.key, required this.controller});

  @override
  State<DiagnosticsView> createState() => _DiagnosticsViewState();
}

class _DiagnosticsViewState extends State<DiagnosticsView> {
  final TextEditingController _probeUrlCtrl = TextEditingController();
  String _levelFilter = 'ALL';

  @override
  void dispose() {
    _probeUrlCtrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final l = widget.controller.l10n;
    final pc = widget.controller.portCheckResult;
    final logs = widget.controller.logs.where((entry) {
      if (_levelFilter == 'ALL') return true;
      return entry.level.toUpperCase() == _levelFilter;
    }).toList();

    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 4, 20, 14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              IconButton(
                onPressed: () => widget.controller.setScreen(AppScreen.list),
                icon: const Icon(Icons.arrow_back, color: kTextPrimary),
              ),
              const SizedBox(width: 6),
              Expanded(
                child: Text(
                  l.diagnosticsTitle,
                  style: const TextStyle(
                    color: kTextPrimary,
                    fontSize: 20,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
              OutlinedButton.icon(
                style: OutlinedButton.styleFrom(
                  foregroundColor: kTextPrimary,
                  side: const BorderSide(color: kBorderColor),
                ),
                onPressed: () async {
                  final out = await FilePicker.platform.saveFile(
                    fileName: 'turbotorrent.log',
                    allowedExtensions: const ['log'],
                  );
                  if (out != null && out.isNotEmpty && widget.controller.enableDaemon) {
                    final n = await widget.controller.daemon.exportLogs(out);
                    if (context.mounted) {
                      ScaffoldMessenger.of(context).showSnackBar(
                        SnackBar(
                          content: Text(l.tr(
                            'Wyeksportowano $n wpisów do $out',
                            'Exported $n log lines to $out',
                          )),
                        ),
                      );
                    }
                  }
                },
                icon: const Icon(Icons.save_alt_rounded, size: 17),
                label: Text(l.tr('Eksportuj log do pliku', 'Export log')),
              ),
            ],
          ),
          const SizedBox(height: 12),
          NavySectionCard(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                NavySectionHeader(
                  icon: Icons.radar_rounded,
                  title: l.tr('Test portu i dostępności z internetu',
                      'Port & internet reachability test'),
                  subtitle:
                      '${l.tr('Port nasłuchu', 'Listen port')}: ${widget.controller.listenPort}  •  NAT: ${widget.controller.natStatus.isEmpty ? "-" : widget.controller.natStatus}',
                ),
                const SizedBox(height: 12),
                Row(
                  children: [
                    Expanded(
                      child: TextField(
                        controller: _probeUrlCtrl,
                        style:
                            const TextStyle(color: kTextPrimary, fontSize: 13),
                        decoration: navyInputDecoration(
                          hintText: l.tr(
                            'Opcjonalny URL zewn. testu portu (domyślnie NAT + IP)',
                            'Optional external port-check URL (default: NAT + public IP)',
                          ),
                        ),
                      ),
                    ),
                    const SizedBox(width: 10),
                    ElevatedButton.icon(
                      style: ElevatedButton.styleFrom(
                        backgroundColor: kPrimaryColor,
                        foregroundColor: Colors.white,
                        padding: const EdgeInsets.symmetric(
                            horizontal: 16, vertical: 14),
                      ),
                      onPressed: widget.controller.portChecking
                          ? null
                          : () => widget.controller.runPortCheck(
                                probeUrl: _probeUrlCtrl.text.trim(),
                              ),
                      icon: const Icon(Icons.network_check_rounded, size: 18),
                      label: Text(widget.controller.portChecking
                          ? l.tr('Sprawdzanie...', 'Checking...')
                          : l.tr('Sprawdź port', 'Check port')),
                    ),
                  ],
                ),
                if (pc != null) ...[
                  const SizedBox(height: 10),
                  Container(
                    padding: const EdgeInsets.all(12),
                    decoration: BoxDecoration(
                      color: kBackgroundColor,
                      borderRadius: BorderRadius.circular(12),
                      border: Border.all(
                        color: pc.killswitchActive || !pc.localBound
                            ? Colors.redAccent
                            : (pc.externallyReachable == true
                                ? Colors.greenAccent
                                : kAccentGlow),
                      ),
                    ),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          pc.message,
                          style: const TextStyle(
                            color: kTextPrimary,
                            fontSize: 13,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                        if (pc.externalIp != null &&
                            pc.externalIp!.isNotEmpty) ...[
                          const SizedBox(height: 4),
                          Text(
                            '${l.tr('Publiczne IP', 'Public IP')}: ${pc.externalIp}',
                            style: const TextStyle(
                              color: kAccentGlow,
                              fontSize: 12,
                            ),
                          ),
                        ],
                      ],
                    ),
                  ),
                ],
              ],
            ),
          ),
          const SizedBox(height: 12),
          Expanded(
            child: NavySectionCard(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Row(
                    children: [
                      Expanded(
                        child: Text(
                          '${l.tr('Logi silnika na żywo', 'Live daemon logs')} (${logs.length})',
                          style: const TextStyle(
                            color: kTextPrimary,
                            fontSize: 15,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                      ),
                      for (final lvl in const ['ALL', 'INFO', 'WARN', 'ERROR'])
                        Padding(
                          padding: const EdgeInsets.only(left: 6),
                          child: ChoiceChip(
                            label: Text(lvl, style: const TextStyle(fontSize: 11)),
                            selected: _levelFilter == lvl,
                            selectedColor: kPrimaryColor,
                            backgroundColor: kBackgroundColor,
                            onSelected: (_) =>
                                setState(() => _levelFilter = lvl),
                          ),
                        ),
                    ],
                  ),
                  const SizedBox(height: 10),
                  Expanded(
                    child: Container(
                      padding: const EdgeInsets.all(10),
                      decoration: BoxDecoration(
                        color: kBackgroundColor,
                        borderRadius: BorderRadius.circular(12),
                        border: Border.all(color: kBorderColor),
                      ),
                      child: logs.isEmpty
                          ? Center(
                              child: Text(
                                l.tr('Brak wpisów w logu.', 'No log entries.'),
                                style: const TextStyle(
                                    color: kTextSecondary, fontSize: 12.5),
                              ),
                            )
                          : ListView.builder(
                              reverse: true,
                              itemCount: logs.length,
                              itemBuilder: (_, idx) {
                                final entry = logs[logs.length - 1 - idx];
                                Color c = kTextSecondary;
                                if (entry.level == 'ERROR') {
                                  c = Colors.redAccent;
                                } else if (entry.level == 'WARN') {
                                  c = Colors.amberAccent;
                                } else if (entry.level == 'INFO') {
                                  c = kAccentGlow;
                                }
                                return Padding(
                                  padding:
                                      const EdgeInsets.symmetric(vertical: 2),
                                  child: Text(
                                    '[${entry.level}] [${entry.target}] ${entry.message}',
                                    style: TextStyle(
                                      color: c,
                                      fontSize: 12,
                                      fontFamily: 'Consolas',
                                    ),
                                  ),
                                );
                              },
                            ),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }
}
