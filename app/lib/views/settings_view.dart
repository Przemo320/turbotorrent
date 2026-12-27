import 'dart:io';

import 'package:file_picker/file_picker.dart';
import 'package:flutter/material.dart';
import 'package:window_manager/window_manager.dart';

import '../models.dart';
import '../state/app_controller.dart';
import '../theme.dart';
import '../widgets/common_widgets.dart';

class SettingsView extends StatefulWidget {
  final AppController controller;

  const SettingsView({super.key, required this.controller});

  @override
  State<SettingsView> createState() => _SettingsViewState();
}

class _SettingsViewState extends State<SettingsView> {
  final _dirCtrl = TextEditingController();
  final _incompleteDirCtrl = TextEditingController();
  final _portCtrl = TextEditingController();
  final _cacheCtrl = TextEditingController();
  final _peersCtrl = TextEditingController();
  final _dlCtrl = TextEditingController();
  final _ulCtrl = TextEditingController();
  final _activeDlCtrl = TextEditingController();
  final _activeUlCtrl = TextEditingController();
  final _schedStartCtrl = TextEditingController();
  final _schedEndCtrl = TextEditingController();
  final _schedDlCtrl = TextEditingController();
  final _schedUlCtrl = TextEditingController();
  final _tokenCtrl = TextEditingController();
  final _updateUrlCtrl = TextEditingController();
  final _ipBlockCtrl = TextEditingController();

  final _catNameCtrl = TextEditingController();
  final _catDirCtrl = TextEditingController();
  String _catColor = '#2F6BFF';

  EngineConfig? _syncedConfig;
  bool _enableDht = true;
  bool _enablePex = true;
  bool _enableWebseeds = true;
  bool _enableUpnp = true;
  bool _enableUtp = true;
  bool _enableLpd = true;
  bool _enableMse = true;
  bool _requireEncryption = false;
  bool _enablePublicTrackers = true;
  bool _schedulerEnabled = false;
  bool _enableIpFilter = false;
  String _bindInterface = '';
  String _onCompleteAction = 'none';
  bool _saving = false;

  @override
  void initState() {
    super.initState();
    _loadFromConfig(widget.controller.config);
  }

  @override
  void didUpdateWidget(covariant SettingsView oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!identical(_syncedConfig, widget.controller.config) &&
        widget.controller.config != null) {
      _loadFromConfig(widget.controller.config);
    }
  }

  void _loadFromConfig(EngineConfig? cfg) {
    final c = cfg ??
        const EngineConfig(
          downloadDir: '',
          listenPort: 51413,
          maxPeersPerTorrent: 400,
          maxDownloadKbps: 0,
          maxUploadKbps: 0,
          enableDht: true,
          enablePex: true,
          enableWebseeds: true,
          tcpOnlyPriority: true,
          preallocateFiles: true,
          enableUpnp: true,
          enableMse: true,
          enableUtp: true,
          enableLpd: true,
          schedulerEnabled: false,
          schedulerStartHour: 8,
          schedulerEndHour: 22,
          schedulerDlKbps: 0,
          schedulerUlKbps: 0,
          enableIpFilter: false,
          ipBlocklistText: '',
        );
    _syncedConfig = cfg;
    _dirCtrl.text = c.downloadDir;
    _incompleteDirCtrl.text = c.incompleteDir;
    _portCtrl.text = '${c.listenPort}';
    _cacheCtrl.text = '${c.writeCacheMb}';
    _peersCtrl.text = '${c.maxPeersPerTorrent}';
    _dlCtrl.text = '${c.maxDownloadKbps}';
    _ulCtrl.text = '${c.maxUploadKbps}';
    _activeDlCtrl.text = '${c.maxActiveDownloads}';
    _activeUlCtrl.text = '${c.maxActiveSeeds}';
    _schedStartCtrl.text = '${c.schedulerStartHour}';
    _schedEndCtrl.text = '${c.schedulerEndHour}';
    _schedDlCtrl.text = '${c.schedulerDlKbps}';
    _schedUlCtrl.text = '${c.schedulerUlKbps}';
    _tokenCtrl.text = c.apiAuthToken;
    _updateUrlCtrl.text = c.updateCheckUrl;
    _ipBlockCtrl.text = c.ipBlocklistText;
    _enableDht = c.enableDht;
    _enablePex = c.enablePex;
    _enableWebseeds = c.enableWebseeds;
    _enableUpnp = c.enableUpnp;
    _enableUtp = c.enableUtp;
    _enableLpd = c.enableLpd;
    _enableMse = c.enableMse;
    _requireEncryption = c.requireEncryption;
    _enablePublicTrackers = c.enablePublicTrackers;
    _schedulerEnabled = c.schedulerEnabled;
    _enableIpFilter = c.enableIpFilter;
    _bindInterface = c.bindInterface;
    _onCompleteAction =
        const ['none', 'quit', 'sleep', 'shutdown'].contains(c.onCompleteAction)
            ? c.onCompleteAction
            : 'none';
  }

  @override
  void dispose() {
    _dirCtrl.dispose();
    _incompleteDirCtrl.dispose();
    _portCtrl.dispose();
    _cacheCtrl.dispose();
    _peersCtrl.dispose();
    _dlCtrl.dispose();
    _ulCtrl.dispose();
    _activeDlCtrl.dispose();
    _activeUlCtrl.dispose();
    _schedStartCtrl.dispose();
    _schedEndCtrl.dispose();
    _schedDlCtrl.dispose();
    _schedUlCtrl.dispose();
    _tokenCtrl.dispose();
    _updateUrlCtrl.dispose();
    _ipBlockCtrl.dispose();
    _catNameCtrl.dispose();
    _catDirCtrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final l = widget.controller.l10n;
    final interfaces = widget.controller.interfaces;
    final upd = widget.controller.updateResult;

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
                  l.settings,
                  style: const TextStyle(
                    color: kTextPrimary,
                    fontSize: 20,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
              ElevatedButton.icon(
                style: ElevatedButton.styleFrom(
                  backgroundColor: kPrimaryColor,
                  foregroundColor: Colors.white,
                  shape: RoundedRectangleBorder(
                    borderRadius: BorderRadius.circular(12),
                  ),
                ),
                onPressed: _saving ? null : _saveAll,
                icon: const Icon(Icons.save_rounded, size: 18),
                label: Text(_saving
                    ? l.tr('Zapisywanie...', 'Saving...')
                    : l.tr('Zapisz ustawienia', 'Save settings')),
              ),
            ],
          ),
          const SizedBox(height: 12),
          Expanded(
            child: SingleChildScrollView(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                NavySectionCard(
                  child: Row(
                    children: [
                      Expanded(
                        child: Text(
                          l.languageLabel,
                          style: const TextStyle(
                            color: kTextPrimary,
                            fontSize: 15,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                      ),
                      SegmentedButton<String>(
                        segments: const [
                          ButtonSegment(value: 'pl', label: Text('Polski')),
                          ButtonSegment(value: 'en', label: Text('English')),
                        ],
                        selected: {widget.controller.locale.languageCode},
                        onSelectionChanged: (sel) {
                          if (sel.isNotEmpty) {
                            widget.controller.setLocale(sel.first);
                          }
                        },
                      ),
                    ],
                  ),
                ),
                const SizedBox(height: 12),
                NavySectionCard(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      NavySectionHeader(
                        icon: Icons.speed_rounded,
                        title: l.limitsSectionTitle,
                      ),
                      const SizedBox(height: 12),
                      Wrap(
                        spacing: 10,
                        runSpacing: 10,
                        children: [
                          SizedBox(
                            width: 190,
                            child: TextField(
                              controller: _dlCtrl,
                              keyboardType: TextInputType.number,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: '0',
                                labelText: l.tr('Maks. pobieranie (KB/s)',
                                    'Max download (KB/s)'),
                              ),
                            ),
                          ),
                          SizedBox(
                            width: 190,
                            child: TextField(
                              controller: _ulCtrl,
                              keyboardType: TextInputType.number,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: '0',
                                labelText: l.tr('Maks. wysyłanie (KB/s)',
                                    'Max upload (KB/s)'),
                              ),
                            ),
                          ),
                          SizedBox(
                            width: 190,
                            child: TextField(
                              controller: _peersCtrl,
                              keyboardType: TextInputType.number,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: '400',
                                labelText: l.tr('Maks. peerów / torrent',
                                    'Max peers / torrent'),
                              ),
                            ),
                          ),
                          SizedBox(
                            width: 190,
                            child: TextField(
                              controller: _activeDlCtrl,
                              keyboardType: TextInputType.number,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: '5',
                                labelText: l.tr('Kolejka: aktywne pobrania',
                                    'Queue: max active DL'),
                              ),
                            ),
                          ),
                          SizedBox(
                            width: 190,
                            child: TextField(
                              controller: _activeUlCtrl,
                              keyboardType: TextInputType.number,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: '5',
                                labelText: l.tr('Kolejka: aktywne seedy',
                                    'Queue: max active seeds'),
                              ),
                            ),
                          ),
                          SizedBox(
                            width: 190,
                            child: TextField(
                              controller: _cacheCtrl,
                              keyboardType: TextInputType.number,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: '128',
                                labelText: l.tr('Bufor zapisu RAM (MB)',
                                    'RAM write cache (MB)'),
                              ),
                            ),
                          ),
                        ],
                      ),
                      const SizedBox(height: 12),
                      SwitchListTile(
                        contentPadding: EdgeInsets.zero,
                        activeThumbColor: kPrimaryColor,
                        value: _schedulerEnabled,
                        onChanged: (v) =>
                            setState(() => _schedulerEnabled = v),
                        title: Text(
                          l.schedulerTitle,
                          style: const TextStyle(
                              color: kTextPrimary, fontSize: 13.5),
                        ),
                      ),
                      Wrap(
                        spacing: 10,
                        runSpacing: 10,
                        children: [
                          SizedBox(
                            width: 140,
                            child: TextField(
                              controller: _schedStartCtrl,
                              keyboardType: TextInputType.number,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: '8',
                                labelText: l.tr('Od godz. (0-23)', 'From hr'),
                              ),
                            ),
                          ),
                          SizedBox(
                            width: 140,
                            child: TextField(
                              controller: _schedEndCtrl,
                              keyboardType: TextInputType.number,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: '22',
                                labelText: l.tr('Do godz. (0-23)', 'To hr'),
                              ),
                            ),
                          ),
                          SizedBox(
                            width: 185,
                            child: TextField(
                              controller: _schedDlCtrl,
                              keyboardType: TextInputType.number,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: '0',
                                labelText: l.tr('Limit DL w harmonogramie',
                                    'Scheduled DL (KB/s)'),
                              ),
                            ),
                          ),
                          SizedBox(
                            width: 185,
                            child: TextField(
                              controller: _schedUlCtrl,
                              keyboardType: TextInputType.number,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: '0',
                                labelText: l.tr('Limit UL w harmonogramie',
                                    'Scheduled UL (KB/s)'),
                              ),
                            ),
                          ),
                        ],
                      ),
                    ],
                  ),
                ),
                const SizedBox(height: 12),
                NavySectionCard(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      NavySectionHeader(
                        icon: Icons.folder_copy_outlined,
                        title: l.tr('Foldery i kategorie',
                            'Folders & Categories'),
                      ),
                      const SizedBox(height: 12),
                      Row(
                        children: [
                          Expanded(
                            child: TextField(
                              controller: _dirCtrl,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: 'C:\\Users\\...\\Downloads',
                                labelText: l.tr('Domyślny folder pobierania',
                                    'Default download folder'),
                              ),
                            ),
                          ),
                          const SizedBox(width: 8),
                          ElevatedButton(
                            style: ElevatedButton.styleFrom(
                              backgroundColor: kSurfaceActive,
                              foregroundColor: kTextPrimary,
                              padding: const EdgeInsets.symmetric(
                                  horizontal: 14, vertical: 14),
                            ),
                            onPressed: () async {
                              final d =
                                  await FilePicker.platform.getDirectoryPath();
                              if (d != null && d.isNotEmpty) {
                                setState(() => _dirCtrl.text = d);
                              }
                            },
                            child: Text(l.tr('Wybierz', 'Browse')),
                          ),
                        ],
                      ),
                      const SizedBox(height: 10),
                      Row(
                        children: [
                          Expanded(
                            child: TextField(
                              controller: _incompleteDirCtrl,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: l.tr(
                                  'Puste = pobieranie od razu do folderu docelowego',
                                  'Empty = download directly to final folder',
                                ),
                                labelText: l.incompleteDirLabel,
                              ),
                            ),
                          ),
                          const SizedBox(width: 8),
                          ElevatedButton(
                            style: ElevatedButton.styleFrom(
                              backgroundColor: kSurfaceActive,
                              foregroundColor: kTextPrimary,
                              padding: const EdgeInsets.symmetric(
                                  horizontal: 14, vertical: 14),
                            ),
                            onPressed: () async {
                              final d =
                                  await FilePicker.platform.getDirectoryPath();
                              if (d != null && d.isNotEmpty) {
                                setState(() => _incompleteDirCtrl.text = d);
                              }
                            },
                            child: Text(l.tr('Wybierz', 'Browse')),
                          ),
                        ],
                      ),
                      const SizedBox(height: 14),
                      Wrap(
                        spacing: 8,
                        runSpacing: 8,
                        crossAxisAlignment: WrapCrossAlignment.center,
                        children: [
                          SizedBox(
                            width: 170,
                            child: TextField(
                              controller: _catNameCtrl,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: l.tr('Nowa kategoria',
                                    'New category'),
                              ),
                            ),
                          ),
                          SizedBox(
                            width: 240,
                            child: TextField(
                              controller: _catDirCtrl,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: l.tr('Osobny folder kategorii',
                                    'Category download folder'),
                              ),
                            ),
                          ),
                          for (final hex in const [
                            '#2F6BFF',
                            '#3DDC97',
                            '#FFBE3D',
                            '#FF6B8B',
                            '#A77BFF',
                          ])
                            InkWell(
                              onTap: () => setState(() => _catColor = hex),
                              child: Container(
                                width: 22,
                                height: 22,
                                decoration: BoxDecoration(
                                  color: colorFromHex(hex),
                                  shape: BoxShape.circle,
                                  border: Border.all(
                                    color: _catColor == hex
                                        ? Colors.white
                                        : Colors.transparent,
                                    width: 2,
                                  ),
                                ),
                              ),
                            ),
                          ElevatedButton(
                            style: ElevatedButton.styleFrom(
                              backgroundColor: kSurfaceActive,
                              foregroundColor: kTextPrimary,
                            ),
                            onPressed: () async {
                              final name = _catNameCtrl.text.trim();
                              if (name.isEmpty) return;
                              final updated = [
                                ...widget.controller.categories
                                    .where((c) => c.name != name),
                                CategoryConfig(
                                  name: name,
                                  colorHex: _catColor,
                                  downloadDir: _catDirCtrl.text.trim(),
                                ),
                              ];
                              _catNameCtrl.clear();
                              _catDirCtrl.clear();
                              await widget.controller.saveCategories(updated);
                            },
                            child: Text(l.tr('Dodaj kategorię', 'Add')),
                          ),
                        ],
                      ),
                      const SizedBox(height: 10),
                      for (final c in widget.controller.categories)
                        Container(
                          margin: const EdgeInsets.only(bottom: 6),
                          padding: const EdgeInsets.symmetric(
                              horizontal: 12, vertical: 8),
                          decoration: BoxDecoration(
                            color: kBackgroundColor,
                            borderRadius: BorderRadius.circular(12),
                            border: Border.all(color: kBorderColor),
                          ),
                          child: Row(
                            children: [
                              Container(
                                width: 10,
                                height: 10,
                                decoration: BoxDecoration(
                                  color: colorFromHex(c.colorHex),
                                  shape: BoxShape.circle,
                                ),
                              ),
                              const SizedBox(width: 10),
                              Expanded(
                                child: Text(
                                  '${c.name}  •  ${c.downloadDir.isEmpty ? l.tr("Domyślny folder", "Default folder") : c.downloadDir}',
                                  style: const TextStyle(
                                      color: kTextPrimary, fontSize: 12.5),
                                ),
                              ),
                              IconButton(
                                onPressed: () async {
                                  final updated = widget.controller.categories
                                      .where((x) => x.name != c.name)
                                      .toList();
                                  await widget.controller
                                      .saveCategories(updated);
                                },
                                icon: const Icon(Icons.delete_outline_rounded,
                                    size: 18, color: Colors.redAccent),
                              ),
                            ],
                          ),
                        ),
                    ],
                  ),
                ),
                const SizedBox(height: 12),
                NavySectionCard(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      NavySectionHeader(
                        icon: Icons.security_rounded,
                        title: l.tr('Sieć, VPN i protokoły',
                            'Network, VPN & Protocols'),
                      ),
                      const SizedBox(height: 12),
                      Row(
                        children: [
                          SizedBox(
                            width: 150,
                            child: TextField(
                              controller: _portCtrl,
                              keyboardType: TextInputType.number,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: '51413',
                                labelText: l.tr('Port TCP/UDP', 'Listen port'),
                              ),
                            ),
                          ),
                          const SizedBox(width: 12),
                          Expanded(
                            child: DropdownButtonFormField<String>(
                              isExpanded: true,
                              initialValue: interfaces.any((i) =>
                                      i.ip == _bindInterface ||
                                      i.name == _bindInterface)
                                  ? interfaces
                                      .firstWhere((i) =>
                                          i.ip == _bindInterface ||
                                          i.name == _bindInterface)
                                      .ip
                                  : '',
                              dropdownColor: kSurfaceColor,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: l.tr('Dowolny interfejs',
                                    'Any interface'),
                                labelText: l.tr(
                                  'Wiąż z interfejsem (blokada ruchu przy zniknięciu VPN)',
                                  'Bind to interface (VPN kill-switch)',
                                ),
                              ),
                              items: [
                                DropdownMenuItem(
                                  value: '',
                                  child: Text(l.tr('Dowolny (bez blokady VPN)',
                                      'Any (no VPN lock)')),
                                ),
                                for (final iface in interfaces)
                                  DropdownMenuItem(
                                    value: iface.ip,
                                    child: Text(
                                      '${iface.name} (${iface.ip}) • ${iface.isUp ? 'UP' : 'DOWN'}',
                                    ),
                                  ),
                              ],
                              onChanged: (v) =>
                                  setState(() => _bindInterface = v ?? ''),
                            ),
                          ),
                          const SizedBox(width: 8),
                          IconButton(
                            tooltip: l.tr('Odśwież listę interfejsów',
                                'Refresh interfaces'),
                            onPressed: widget.controller.loadInterfaces,
                            icon: const Icon(Icons.refresh_rounded,
                                color: kAccentGlow),
                          ),
                        ],
                      ),
                      if (widget.controller.killswitchActive ||
                          widget.controller.boundInterfaceIp != null)
                        Padding(
                          padding: const EdgeInsets.only(top: 8),
                          child: Row(
                            children: [
                              Icon(
                                widget.controller.killswitchActive
                                    ? Icons.shield_outlined
                                    : Icons.verified_user_outlined,
                                size: 16,
                                color: widget.controller.killswitchActive
                                    ? Colors.redAccent
                                    : Colors.greenAccent,
                              ),
                              const SizedBox(width: 6),
                              Text(
                                widget.controller.killswitchActive
                                    ? l.tr(
                                        'Kill-Switch aktywny — ruch zablokowany do powrotu interfejsu.',
                                        'Kill-Switch engaged — traffic paused until interface returns.',
                                      )
                                    : l.tr(
                                        'Ruch związany z IP: ${widget.controller.boundInterfaceIp}',
                                        'Traffic strictly bound to IP: ${widget.controller.boundInterfaceIp}',
                                      ),
                                style: TextStyle(
                                  color: widget.controller.killswitchActive
                                      ? Colors.redAccent
                                      : Colors.greenAccent,
                                  fontSize: 12,
                                ),
                              ),
                            ],
                          ),
                        ),
                      const SizedBox(height: 8),
                      SwitchListTile(
                        contentPadding: EdgeInsets.zero,
                        activeThumbColor: kPrimaryColor,
                        value: _requireEncryption,
                        onChanged: (v) =>
                            setState(() => _requireEncryption = v),
                        title: Text(
                          l.tr('Tylko szyfrowane połączenia',
                              'Encrypted connections only'),
                          style: const TextStyle(
                              color: kTextPrimary, fontSize: 13.5),
                        ),
                      ),
                      SwitchListTile(
                        contentPadding: EdgeInsets.zero,
                        activeThumbColor: kPrimaryColor,
                        value: _enablePublicTrackers,
                        onChanged: (v) =>
                            setState(() => _enablePublicTrackers = v),
                        title: Text(
                          l.autoPublicTrackers,
                          style: const TextStyle(
                              color: kTextPrimary, fontSize: 13.5),
                        ),
                      ),
                      Wrap(
                        spacing: 12,
                        children: [
                          _miniToggle('DHT (BEP 5/32)', _enableDht,
                              (v) => setState(() => _enableDht = v)),
                          _miniToggle('PEX', _enablePex,
                              (v) => setState(() => _enablePex = v)),
                          _miniToggle('uTP (LEDBAT)', _enableUtp,
                              (v) => setState(() => _enableUtp = v)),
                          _miniToggle('WebSeeds', _enableWebseeds,
                              (v) => setState(() => _enableWebseeds = v)),
                          _miniToggle('LPD', _enableLpd,
                              (v) => setState(() => _enableLpd = v)),
                          _miniToggle('UPnP / NAT-PMP', _enableUpnp,
                              (v) => setState(() => _enableUpnp = v)),
                          _miniToggle('MSE / PE', _enableMse,
                              (v) => setState(() => _enableMse = v)),
                        ],
                      ),
                      const SizedBox(height: 8),
                      SwitchListTile(
                        contentPadding: EdgeInsets.zero,
                        activeThumbColor: kPrimaryColor,
                        value: _enableIpFilter,
                        onChanged: (v) => setState(() => _enableIpFilter = v),
                        title: Text(
                          l.ipFilterTitle,
                          style: const TextStyle(
                              color: kTextPrimary, fontSize: 13.5),
                        ),
                      ),
                      TextField(
                        controller: _ipBlockCtrl,
                        maxLines: 3,
                        style: const TextStyle(
                            color: kTextPrimary, fontSize: 12.5),
                        decoration: navyInputDecoration(
                          hintText: l.tr(
                            'np. 192.168.1.0/24 lub 1.2.3.4-1.2.3.20 (jedna reguła na linię)',
                            'e.g. 192.168.1.0/24 or 1.2.3.4-1.2.3.20 (one per line)',
                          ),
                          labelText: l.tr('Lista blokowanych adresów / zakresów',
                              'Blocked IPs / CIDR ranges'),
                        ),
                      ),
                      const SizedBox(height: 10),
                      TextField(
                        controller: _tokenCtrl,
                        style: const TextStyle(
                            color: kTextPrimary, fontSize: 13),
                        decoration: navyInputDecoration(
                          hintText: l.tr('Puste = dostęp tylko lokalny bez hasła',
                              'Empty = passwordless local access'),
                          labelText: l.tr('Token autoryzacji API (Authorization)',
                              'API Auth Token (Authorization header)'),
                        ),
                      ),
                    ],
                  ),
                ),
                const SizedBox(height: 12),
                NavySectionCard(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      NavySectionHeader(
                        icon: Icons.system_update_alt_rounded,
                        title: l.tr('System Windows i aktualizacje',
                            'Windows System & Updates'),
                      ),
                      const SizedBox(height: 8),
                      SwitchListTile(
                        contentPadding: EdgeInsets.zero,
                        activeThumbColor: kPrimaryColor,
                        value: widget.controller.autostartEnabled,
                        onChanged: widget.controller.setAutostart,
                        title: Text(
                          l.autostartWindows,
                          style: const TextStyle(
                              color: kTextPrimary, fontSize: 13.5),
                        ),
                      ),
                      SwitchListTile(
                        contentPadding: EdgeInsets.zero,
                        activeThumbColor: kPrimaryColor,
                        value: widget.controller.minimizeToTray,
                        onChanged: widget.controller.setMinimizeToTray,
                        title: Text(
                          l.tr('Minimalizuj do zasobnika systemowego',
                              'Minimize to system tray'),
                          style: const TextStyle(
                              color: kTextPrimary, fontSize: 13.5),
                        ),
                      ),
                      const SizedBox(height: 6),
                      DropdownButtonFormField<String>(
                        isExpanded: true,
                        initialValue: _onCompleteAction,
                        dropdownColor: kSurfaceColor,
                        style: const TextStyle(
                            color: kTextPrimary, fontSize: 13),
                        decoration: navyInputDecoration(
                          hintText: l.onCompleteActionLabel,
                          labelText: l.onCompleteActionLabel,
                        ),
                        items: [
                          DropdownMenuItem(
                            value: 'none',
                            child: Text(l.tr('Nic nie rób', 'Do nothing')),
                          ),
                          DropdownMenuItem(
                            value: 'quit',
                            child: Text(l.tr('Zamknij TurboTorrent',
                                'Close TurboTorrent')),
                          ),
                          DropdownMenuItem(
                            value: 'sleep',
                            child: Text(l.tr('Uśpij komputer',
                                'Sleep computer')),
                          ),
                          DropdownMenuItem(
                            value: 'shutdown',
                            child: Text(l.tr('Wyłącz komputer',
                                'Shut down computer')),
                          ),
                        ],
                        onChanged: (v) =>
                            setState(() => _onCompleteAction = v ?? 'none'),
                      ),
                      const SizedBox(height: 6),
                      SwitchListTile(
                        contentPadding: EdgeInsets.zero,
                        activeThumbColor: kPrimaryColor,
                        value: widget.controller.notifyOnComplete,
                        onChanged: (v) => widget.controller
                            .setNotificationPrefs(onComplete: v),
                        title: Text(
                          l.tr('Powiadomienie po ukończeniu pobierania',
                              'Notify on download completion'),
                          style: const TextStyle(
                              color: kTextPrimary, fontSize: 13.5),
                        ),
                      ),
                      SwitchListTile(
                        contentPadding: EdgeInsets.zero,
                        activeThumbColor: kPrimaryColor,
                        value: widget.controller.notifyOnError,
                        onChanged: (v) =>
                            widget.controller.setNotificationPrefs(onError: v),
                        title: Text(
                          l.tr('Powiadomienie o błędzie dysku',
                              'Notify on disk error'),
                          style: const TextStyle(
                              color: kTextPrimary, fontSize: 13.5),
                        ),
                      ),
                      SwitchListTile(
                        contentPadding: EdgeInsets.zero,
                        activeThumbColor: kPrimaryColor,
                        value: widget.controller.notifyOnRss,
                        onChanged: (v) =>
                            widget.controller.setNotificationPrefs(onRss: v),
                        title: Text(
                          l.tr('Powiadomienie o nowym elemencie z RSS',
                              'Notify on new RSS match'),
                          style: const TextStyle(
                              color: kTextPrimary, fontSize: 13.5),
                        ),
                      ),
                      if (Platform.isWindows) ...[
                        const SizedBox(height: 6),
                        Align(
                          alignment: Alignment.centerLeft,
                          child: OutlinedButton.icon(
                            style: OutlinedButton.styleFrom(
                              foregroundColor: kTextPrimary,
                              side: const BorderSide(color: kBorderColor),
                            ),
                            onPressed: () async {
                              final ok =
                                  await windowManager.registerAssociations();
                              if (context.mounted) {
                                ScaffoldMessenger.of(context).showSnackBar(
                                  SnackBar(
                                    content: Text(
                                      ok
                                          ? l.tr(
                                              'Skojarzono pliki .torrent i linki magnet.',
                                              'Associated .torrent files and magnet links.',
                                            )
                                          : l.tr(
                                              'Nie udało się zapisać skojarzeń.',
                                              'Could not register associations.',
                                            ),
                                    ),
                                  ),
                                );
                              }
                            },
                            icon: const Icon(Icons.extension_rounded, size: 17),
                            label: Text(l.tr(
                              'Skojarz .torrent i magnet z TurboTorrent',
                              'Associate .torrent and magnet links',
                            )),
                          ),
                        ),
                      ],
                      const SizedBox(height: 12),
                      Row(
                        children: [
                          Expanded(
                            child: TextField(
                              controller: _updateUrlCtrl,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: 'https://.../version.json',
                                labelText: l.tr('URL pliku JSON z wersją',
                                    'Version manifest JSON URL'),
                              ),
                            ),
                          ),
                          const SizedBox(width: 8),
                          ElevatedButton(
                            style: ElevatedButton.styleFrom(
                              backgroundColor: kSurfaceActive,
                              foregroundColor: kTextPrimary,
                              padding: const EdgeInsets.symmetric(
                                  horizontal: 14, vertical: 14),
                            ),
                            onPressed: widget.controller.checkingUpdate
                                ? null
                                : () => widget.controller.runUpdateCheck(
                                      url: _updateUrlCtrl.text.trim(),
                                    ),
                            child: Text(widget.controller.checkingUpdate
                                ? l.tr('Sprawdzanie...', 'Checking...')
                                : l.tr('Sprawdź aktualizacje',
                                    'Check updates')),
                          ),
                        ],
                      ),
                      if (upd != null) ...[
                        const SizedBox(height: 8),
                        Text(
                          upd.updateAvailable
                              ? l.tr(
                                  'Dostępna nowa wersja: ${upd.latestVersion} (${upd.downloadUrl})',
                                  'Update available: ${upd.latestVersion} (${upd.downloadUrl})',
                                )
                              : l.tr(
                                  'Korzystasz z najnowszej wersji (${upd.currentVersion}).',
                                  'You are on the latest version (${upd.currentVersion}).',
                                ),
                          style: TextStyle(
                            color: upd.updateAvailable
                                ? Colors.greenAccent
                                : kAccentGlow,
                            fontSize: 12.5,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                      ],
                    ],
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

  Widget _miniToggle(String label, bool val, ValueChanged<bool> onChanged) {
    return FilterChip(
      label: Text(label, style: const TextStyle(fontSize: 12)),
      selected: val,
      selectedColor: kPrimaryColor,
      backgroundColor: kBackgroundColor,
      onSelected: onChanged,
    );
  }

  Future<void> _saveAll() async {
    setState(() => _saving = true);
    try {
      final base = widget.controller.config ??
          const EngineConfig(
            downloadDir: '',
            listenPort: 51413,
            maxPeersPerTorrent: 400,
            maxDownloadKbps: 0,
            maxUploadKbps: 0,
            enableDht: true,
            enablePex: true,
            enableWebseeds: true,
            tcpOnlyPriority: true,
            preallocateFiles: true,
            enableUpnp: true,
            enableMse: true,
            enableUtp: true,
            enableLpd: true,
            schedulerEnabled: false,
            schedulerStartHour: 8,
            schedulerEndHour: 22,
            schedulerDlKbps: 0,
            schedulerUlKbps: 0,
            enableIpFilter: false,
            ipBlocklistText: '',
          );
      final updated = base.copyWith(
        downloadDir: _dirCtrl.text.trim(),
        incompleteDir: _incompleteDirCtrl.text.trim(),
        listenPort: (int.tryParse(_portCtrl.text.trim()) ?? base.listenPort)
            .clamp(0, 65535),
        writeCacheMb:
            (int.tryParse(_cacheCtrl.text.trim()) ?? base.writeCacheMb)
                .clamp(8, 2048),
        maxPeersPerTorrent:
            int.tryParse(_peersCtrl.text.trim()) ?? base.maxPeersPerTorrent,
        maxDownloadKbps: int.tryParse(_dlCtrl.text.trim()) ?? 0,
        maxUploadKbps: int.tryParse(_ulCtrl.text.trim()) ?? 0,
        maxActiveDownloads: int.tryParse(_activeDlCtrl.text.trim()) ?? 5,
        maxActiveSeeds: int.tryParse(_activeUlCtrl.text.trim()) ?? 5,
        schedulerEnabled: _schedulerEnabled,
        schedulerStartHour:
            (int.tryParse(_schedStartCtrl.text.trim()) ?? 8).clamp(0, 23),
        schedulerEndHour:
            (int.tryParse(_schedEndCtrl.text.trim()) ?? 22).clamp(0, 23),
        schedulerDlKbps: int.tryParse(_schedDlCtrl.text.trim()) ?? 0,
        schedulerUlKbps: int.tryParse(_schedUlCtrl.text.trim()) ?? 0,
        enableDht: _enableDht,
        enablePex: _enablePex,
        enableWebseeds: _enableWebseeds,
        enableUpnp: _enableUpnp,
        enableUtp: _enableUtp,
        enableLpd: _enableLpd,
        enableMse: _enableMse,
        requireEncryption: _requireEncryption,
        enablePublicTrackers: _enablePublicTrackers,
        enableIpFilter: _enableIpFilter,
        ipBlocklistText: _ipBlockCtrl.text,
        bindInterface: _bindInterface,
        apiAuthToken: _tokenCtrl.text.trim(),
        updateCheckUrl: _updateUrlCtrl.text.trim(),
        onCompleteAction: _onCompleteAction,
      );
      await widget.controller.saveConfig(updated);
      if (mounted) {
        final l = widget.controller.l10n;
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(
            content: Text(l.tr('Zapisano ustawienia.', 'Settings saved.')),
          ),
        );
      }
    } catch (e) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(
            content: Text(e.toString().replaceFirst('Exception: ', '')),
          ),
        );
      }
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }
}
