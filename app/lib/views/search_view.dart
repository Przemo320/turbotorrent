import 'package:file_picker/file_picker.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../models.dart';
import '../state/app_controller.dart';
import '../theme.dart';
import '../widgets/common_widgets.dart';
import '../widgets/dialogs.dart';

class SearchView extends StatefulWidget {
  final AppController controller;

  const SearchView({super.key, required this.controller});

  @override
  State<SearchView> createState() => _SearchViewState();
}

class _SearchViewState extends State<SearchView> {
  final _queryCtrl = TextEditingController();
  final _minSeedsCtrl = TextEditingController(text: '0');
  final _provNameCtrl = TextEditingController();
  final _provUrlCtrl = TextEditingController();
  final _provApiKeyCtrl = TextEditingController();

  String _category = '';
  String _sortBy = 'seeders';
  String _newProvKind = 'torznab';
  bool _showProviders = false;
  bool _detectingLocal = false;
  List<DetectedIndexer> _detectedIndexers = const [];
  final Set<String> _selectedProviderIds = {};
  final Map<String, TestProviderResult> _testResults = {};

  Future<void> _detectLocalIndexers() async {
    if (!widget.controller.enableDaemon || _detectingLocal) return;
    final l = widget.controller.l10n;
    setState(() => _detectingLocal = true);
    try {
      final list = await widget.controller.daemon.detectLocalIndexers();
      if (!mounted) return;
      setState(() => _detectedIndexers = list);
      final activeCount = list.where((e) => e.reachable).length;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            activeCount > 0
                ? l.tr('Wykryto aktywne usługi lokalne: $activeCount',
                    'Detected active local services: $activeCount')
                : l.tr('Nie znaleziono działającego Jackett ani Prowlarr',
                    'No running Jackett or Prowlarr detected'),
          ),
        ),
      );
    } catch (e) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text(e.toString())),
        );
      }
    } finally {
      if (mounted) setState(() => _detectingLocal = false);
    }
  }

  Future<void> _importProvidersJson() async {
    final l = widget.controller.l10n;
    final picked = await FilePicker.platform.pickFiles(
      type: FileType.custom,
      allowedExtensions: const ['json'],
    );
    final path = picked?.files.firstOrNull?.path;
    if (path == null || path.isEmpty || !widget.controller.enableDaemon) return;
    try {
      final res = await widget.controller.daemon.importSearchProviders(path);
      await widget.controller.loadSearchProviders();
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(
            content: Text(
              l.tr('Zaimportowano źródeł: ${res.imported}',
                  'Imported sources: ${res.imported}'),
            ),
          ),
        );
      }
    } catch (e) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text(e.toString())),
        );
      }
    }
  }

  Future<void> _exportProvidersJson() async {
    final l = widget.controller.l10n;
    final out = await FilePicker.platform.saveFile(
      fileName: 'zrodla_wyszukiwania.json',
      allowedExtensions: const ['json'],
    );
    if (out == null || out.isEmpty || !widget.controller.enableDaemon) return;
    try {
      final count = await widget.controller.daemon.exportSearchProviders(out);
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(
            content: Text(
              l.tr('Wyeksportowano $count źródeł do $out',
                  'Exported $count sources to $out'),
            ),
          ),
        );
      }
    } catch (e) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text(e.toString())),
        );
      }
    }
  }

  @override
  void dispose() {
    _queryCtrl.dispose();
    _minSeedsCtrl.dispose();
    _provNameCtrl.dispose();
    _provUrlCtrl.dispose();
    _provApiKeyCtrl.dispose();
    super.dispose();
  }

  Future<void> _submitSearch() async {
    final minS = int.tryParse(_minSeedsCtrl.text.trim()) ?? 0;
    await widget.controller.runSearch(
      query: _queryCtrl.text.trim(),
      category: _category,
      minSeeders: minS < 0 ? 0 : minS,
      sortBy: _sortBy,
      providerIds:
          _selectedProviderIds.isEmpty ? null : _selectedProviderIds.toList(),
    );
  }

  Future<void> _quickDownload(SearchResultItem item) async {
    final l = widget.controller.l10n;
    final target = item.magnetOrTorrent.trim();
    if (target.isEmpty) return;
    final isMagnet = target.toLowerCase().startsWith('magnet:?');
    try {
      await widget.controller.daemon.addTorrent(
        magnetUri: isMagnet ? target : null,
        torrentPath: isMagnet ? null : target,
      );
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(
            content: Text(
              l.tr(
                'Dodano do pobierania: ${item.title}',
                'Added to downloads: ${item.title}',
              ),
            ),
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
    }
  }

  @override
  Widget build(BuildContext context) {
    final l = widget.controller.l10n;
    final providers = widget.controller.searchProviders;
    final results = widget.controller.searchResults;
    final errors = widget.controller.searchErrors;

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
                  l.searchTorrentsTitle,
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
                  side: BorderSide(
                    color: _showProviders ? kPrimaryColor : kBorderColor,
                  ),
                  backgroundColor: _showProviders ? kSurfaceActive : null,
                ),
                onPressed: () =>
                    setState(() => _showProviders = !_showProviders),
                icon: const Icon(Icons.dns_outlined, size: 17),
                label: Text(l.searchSourcesBtn),
              ),
            ],
          ),
          const SizedBox(height: 12),
          NavySectionCard(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Wrap(
                  spacing: 10,
                  runSpacing: 10,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    SizedBox(
                      width: 340,
                      child: TextField(
                        controller: _queryCtrl,
                        onSubmitted: (_) => _submitSearch(),
                        style: const TextStyle(
                            color: kTextPrimary, fontSize: 13.5),
                        decoration: navyInputDecoration(
                          hintText: l.tr(
                            'Wpisz frazę (np. Ubuntu, Blender, Debian)...',
                            'Search query (e.g. Ubuntu, Debian)...',
                          ),
                          prefixIcon: Icons.travel_explore_rounded,
                        ),
                      ),
                    ),
                    SizedBox(
                      width: 175,
                      child: DropdownButtonFormField<String>(
                        isExpanded: true,
                        initialValue: _category,
                        dropdownColor: kSurfaceColor,
                        style: const TextStyle(
                            color: kTextPrimary, fontSize: 13),
                        decoration: navyInputDecoration(
                          hintText: l.tr('Kategoria', 'Category'),
                        ),
                        items: [
                          DropdownMenuItem(
                              value: '', child: Text(l.filterAll)),
                          DropdownMenuItem(
                              value: 'movies',
                              child: Text(l.tr('Filmy', 'Movies'))),
                          DropdownMenuItem(
                              value: 'tv',
                              child: Text(l.tr('Seriale', 'TV Shows'))),
                          DropdownMenuItem(
                              value: 'games',
                              child: Text(l.tr('Gry', 'Games'))),
                          DropdownMenuItem(
                              value: 'software',
                              child: Text(l.tr('Programy', 'Software'))),
                          DropdownMenuItem(
                              value: 'music',
                              child: Text(l.tr('Muzyka', 'Music'))),
                          DropdownMenuItem(
                              value: 'books',
                              child: Text(l.tr('Książki', 'Books'))),
                        ],
                        onChanged: (v) => setState(() => _category = v ?? ''),
                      ),
                    ),
                    SizedBox(
                      width: 125,
                      child: TextField(
                        controller: _minSeedsCtrl,
                        keyboardType: TextInputType.number,
                        style: const TextStyle(
                            color: kTextPrimary, fontSize: 13),
                        decoration: navyInputDecoration(
                          hintText: '0',
                          labelText: l.tr('Min. seedów', 'Min. seeds'),
                        ),
                      ),
                    ),
                    SizedBox(
                      width: 165,
                      child: DropdownButtonFormField<String>(
                        isExpanded: true,
                        initialValue: _sortBy,
                        dropdownColor: kSurfaceColor,
                        style: const TextStyle(
                            color: kTextPrimary, fontSize: 13),
                        decoration: navyInputDecoration(
                          hintText: l.tr('Sortowanie', 'Sort'),
                        ),
                        items: [
                          DropdownMenuItem(
                              value: 'seeders',
                              child: Text(l.tr('Seedy', 'Seeders'))),
                          DropdownMenuItem(
                              value: 'size',
                              child: Text(l.tr('Rozmiar', 'Size'))),
                          DropdownMenuItem(
                              value: 'date',
                              child: Text(l.tr('Data', 'Date'))),
                        ],
                        onChanged: (v) =>
                            setState(() => _sortBy = v ?? 'seeders'),
                      ),
                    ),
                    ElevatedButton.icon(
                      style: ElevatedButton.styleFrom(
                        backgroundColor: kPrimaryColor,
                        foregroundColor: Colors.white,
                        padding: const EdgeInsets.symmetric(
                            horizontal: 18, vertical: 14),
                        shape: RoundedRectangleBorder(
                          borderRadius: BorderRadius.circular(12),
                        ),
                      ),
                      onPressed:
                          widget.controller.searching ? null : _submitSearch,
                      icon: const Icon(Icons.search_rounded, size: 18),
                      label: Text(widget.controller.searching
                          ? l.tr('Szukanie...', 'Searching...')
                          : l.tr('Szukaj', 'Search')),
                    ),
                  ],
                ),
                if (providers.isNotEmpty) ...[
                  const SizedBox(height: 10),
                  SingleChildScrollView(
                    scrollDirection: Axis.horizontal,
                    child: Row(
                      children: [
                        for (final p in providers.where((e) => e.enabled)) ...[
                          NavyTagChip(
                            label: p.name,
                            color: kAccentGlow,
                            selected: _selectedProviderIds.contains(p.id),
                            onTap: () {
                              setState(() {
                                if (_selectedProviderIds.contains(p.id)) {
                                  _selectedProviderIds.remove(p.id);
                                } else {
                                  _selectedProviderIds.add(p.id);
                                }
                              });
                            },
                          ),
                          const SizedBox(width: 8),
                        ],
                      ],
                    ),
                  ),
                ],
              ],
            ),
          ),
          if (_showProviders) ...[
            const SizedBox(height: 12),
            _buildProvidersPanel(providers),
          ],
          if (widget.controller.searchErrorText != null) ...[
            const SizedBox(height: 8),
            Text(
              widget.controller.searchErrorText!,
              style: const TextStyle(color: Colors.redAccent, fontSize: 12.5),
            ),
          ],
          if (errors.isNotEmpty) ...[
            const SizedBox(height: 8),
            Container(
              padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
              decoration: BoxDecoration(
                color: Colors.amberAccent.withValues(alpha: 0.12),
                borderRadius: BorderRadius.circular(12),
                border:
                    Border.all(color: Colors.amberAccent.withValues(alpha: 0.5)),
              ),
              child: Text(
                errors
                    .map((e) => '${e.providerName}: ${e.error}')
                    .join('  •  '),
                style:
                    const TextStyle(color: Colors.amberAccent, fontSize: 12),
              ),
            ),
          ],
          const SizedBox(height: 12),
          Expanded(
            child: results.isEmpty
                ? Center(
                    child: Text(
                      widget.controller.searching
                          ? l.tr('Przeszukiwanie źródeł...',
                              'Searching enabled sources...')
                          : l.tr(
                              'Wpisz zapytanie powyżej, aby wyszukać torrenty z włączonych źródeł.',
                              'Enter a query above to search torrents across enabled sources.',
                            ),
                      style: const TextStyle(
                          color: kTextSecondary, fontSize: 13.5),
                    ),
                  )
                : Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Padding(
                        padding: const EdgeInsets.only(bottom: 8),
                        child: Text(
                          l.tr(
                            'Znaleziono ${results.length} unikalnych wyników (${widget.controller.lastSearchMs} ms)',
                            'Found ${results.length} unique results (${widget.controller.lastSearchMs} ms)',
                          ),
                          style: const TextStyle(
                              color: kTextSecondary, fontSize: 12),
                        ),
                      ),
                      Expanded(
                        child: ListView.separated(
                          itemCount: results.length,
                          separatorBuilder: (_, _) =>
                              const SizedBox(height: 10),
                          itemBuilder: (_, idx) =>
                              _buildResultCard(context, results[idx]),
                        ),
                      ),
                    ],
                  ),
          ),
        ],
      ),
    );
  }

  Widget _buildProvidersPanel(List<SearchProvider> providers) {
    final l = widget.controller.l10n;
    return NavySectionCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          NavySectionHeader(
            icon: Icons.extension_rounded,
            title: l.tr('Zarządzanie źródłami (Torznab / Jackett / Prowlarr / RSS / JSON)',
                'Manage Search Sources (Torznab / Jackett / Prowlarr / RSS / JSON)'),
          ),
          const SizedBox(height: 10),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              OutlinedButton.icon(
                style: OutlinedButton.styleFrom(
                  foregroundColor: kTextPrimary,
                  side: const BorderSide(color: kBorderColor),
                ),
                onPressed: _detectingLocal ? null : _detectLocalIndexers,
                icon: const Icon(Icons.radar_rounded, size: 16),
                label: Text(
                  _detectingLocal
                      ? l.tr('Skanowanie...', 'Scanning...')
                      : l.detectIndexersBtn,
                ),
              ),
              OutlinedButton.icon(
                style: OutlinedButton.styleFrom(
                  foregroundColor: kTextPrimary,
                  side: const BorderSide(color: kBorderColor),
                ),
                onPressed: _importProvidersJson,
                icon: const Icon(Icons.upload_file_rounded, size: 16),
                label: Text(l.importJsonBtn),
              ),
              OutlinedButton.icon(
                style: OutlinedButton.styleFrom(
                  foregroundColor: kTextPrimary,
                  side: const BorderSide(color: kBorderColor),
                ),
                onPressed: _exportProvidersJson,
                icon: const Icon(Icons.download_rounded, size: 16),
                label: Text(l.exportJsonBtn),
              ),
            ],
          ),
          if (_detectedIndexers.isNotEmpty) ...[
            const SizedBox(height: 10),
            for (final d in _detectedIndexers)
              Container(
                margin: const EdgeInsets.only(bottom: 6),
                padding:
                    const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
                decoration: BoxDecoration(
                  color: kSurfaceActive.withValues(alpha: 0.7),
                  borderRadius: BorderRadius.circular(12),
                  border: Border.all(
                    color: d.reachable
                        ? const Color(0xFF34D399).withValues(alpha: 0.5)
                        : kBorderColor,
                  ),
                ),
                child: Row(
                  children: [
                    Icon(
                      d.reachable
                          ? Icons.check_circle_rounded
                          : Icons.radio_button_unchecked_rounded,
                      size: 16,
                      color: d.reachable
                          ? const Color(0xFF34D399)
                          : kTextSecondary,
                    ),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            '${d.name} (:${d.port}) • ${d.reachable ? l.tr('Dostępny', 'Reachable') : l.tr('Nieaktywny', 'Offline')}',
                            style: const TextStyle(
                              color: kTextPrimary,
                              fontSize: 12.5,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                          if (d.hint.isNotEmpty)
                            Text(
                              d.hint,
                              style: const TextStyle(
                                color: kTextSecondary,
                                fontSize: 11.5,
                              ),
                            ),
                        ],
                      ),
                    ),
                    const SizedBox(width: 8),
                    TextButton(
                      onPressed: () {
                        setState(() {
                          _provNameCtrl.text = d.name;
                          if (d.kind == 'torznab' ||
                              d.kind == 'rss' ||
                              d.kind == 'json') {
                            _newProvKind = d.kind;
                          } else {
                            _newProvKind = 'torznab';
                          }
                          _provUrlCtrl.text = d.url;
                        });
                      },
                      child: Text(l.tr('Użyj', 'Use')),
                    ),
                  ],
                ),
              ),
          ],
          const SizedBox(height: 10),
          Wrap(
            spacing: 10,
            runSpacing: 10,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              SizedBox(
                width: 190,
                child: TextField(
                  controller: _provNameCtrl,
                  style: const TextStyle(color: kTextPrimary, fontSize: 13),
                  decoration: navyInputDecoration(
                    hintText: l.tr('Nazwa (np. Jackett)', 'Name (e.g. Jackett)'),
                  ),
                ),
              ),
              SizedBox(
                width: 170,
                child: DropdownButtonFormField<String>(
                  key: ValueKey('prov_kind_$_newProvKind'),
                  isExpanded: true,
                  initialValue: _newProvKind,
                  dropdownColor: kSurfaceColor,
                  style: const TextStyle(color: kTextPrimary, fontSize: 13),
                  decoration: navyInputDecoration(hintText: 'Typ'),
                  items: const [
                    DropdownMenuItem(
                        value: 'torznab', child: Text('Torznab / Jackett')),
                    DropdownMenuItem(value: 'rss', child: Text('RSS ({query})')),
                    DropdownMenuItem(
                        value: 'json', child: Text('JSON ({query})')),
                  ],
                  onChanged: (v) =>
                      setState(() => _newProvKind = v ?? 'torznab'),
                ),
              ),
              SizedBox(
                width: 280,
                child: TextField(
                  controller: _provUrlCtrl,
                  style: const TextStyle(color: kTextPrimary, fontSize: 13),
                  decoration: navyInputDecoration(
                    hintText: 'http://127.0.0.1:9117/api/v2.0/indexers/all/results/torznab',
                    labelText: l.tr('Adres URL endpointu', 'Endpoint URL'),
                  ),
                ),
              ),
              SizedBox(
                width: 180,
                child: TextField(
                  controller: _provApiKeyCtrl,
                  style: const TextStyle(color: kTextPrimary, fontSize: 13),
                  decoration: navyInputDecoration(
                    hintText: l.tr('Opcjonalny klucz API', 'Optional API Key'),
                    labelText: 'API Key',
                  ),
                ),
              ),
              ElevatedButton(
                style: ElevatedButton.styleFrom(
                  backgroundColor: kPrimaryColor,
                  foregroundColor: Colors.white,
                  padding:
                      const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
                ),
                onPressed: () async {
                  final name = _provNameCtrl.text.trim();
                  final url = _provUrlCtrl.text.trim();
                  if (name.isEmpty || url.isEmpty) return;
                  final created = SearchProvider(
                    id: 'prov_${DateTime.now().microsecondsSinceEpoch}',
                    name: name,
                    kind: _newProvKind,
                    url: url,
                    apiKey: _provApiKeyCtrl.text.trim(),
                    enabled: true,
                    builtin: false,
                  );
                  _provNameCtrl.clear();
                  _provUrlCtrl.clear();
                  _provApiKeyCtrl.clear();
                  await widget.controller
                      .saveSearchProviders([...providers, created]);
                },
                child: Text(l.tr('Dodaj źródło', 'Add source')),
              ),
            ],
          ),
          const SizedBox(height: 10),
          for (final p in providers)
            Container(
              margin: const EdgeInsets.only(bottom: 6),
              padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
              decoration: BoxDecoration(
                color: kBackgroundColor,
                borderRadius: BorderRadius.circular(12),
                border: Border.all(color: kBorderColor),
              ),
              child: Row(
                children: [
                  Switch(
                    value: p.enabled,
                    activeThumbColor: kPrimaryColor,
                    onChanged: (val) async {
                      final updated = providers
                          .map((x) => x.id == p.id ? x.copyWith(enabled: val) : x)
                          .toList();
                      await widget.controller.saveSearchProviders(updated);
                    },
                  ),
                  const SizedBox(width: 6),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          '${p.name} (${p.kind.toUpperCase()})',
                          style: const TextStyle(
                            color: kTextPrimary,
                            fontSize: 13,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                        if (_testResults.containsKey(p.id))
                          Text(
                            _testResults[p.id]!.message,
                            style: TextStyle(
                              color: _testResults[p.id]!.ok
                                  ? Colors.greenAccent
                                  : Colors.redAccent,
                              fontSize: 11.5,
                            ),
                          ),
                      ],
                    ),
                  ),
                  OutlinedButton(
                    style: OutlinedButton.styleFrom(
                      foregroundColor: kTextPrimary,
                      side: const BorderSide(color: kBorderColor),
                    ),
                    onPressed: () async {
                      if (!widget.controller.enableDaemon) return;
                      final res =
                          await widget.controller.daemon.testSearchProvider(p);
                      if (mounted) {
                        setState(() => _testResults[p.id] = res);
                      }
                    },
                    child: Text(l.tr('Testuj', 'Test')),
                  ),
                  if (!p.builtin)
                    IconButton(
                      onPressed: () async {
                        final updated =
                            providers.where((x) => x.id != p.id).toList();
                        await widget.controller.saveSearchProviders(updated);
                      },
                      icon: const Icon(Icons.delete_outline_rounded,
                          size: 18, color: Colors.redAccent),
                    ),
                ],
              ),
            ),
        ],
      ),
    );
  }

  Widget _buildResultCard(BuildContext context, SearchResultItem item) {
    final l = widget.controller.l10n;
    final seedColor = item.seeders >= 20
        ? Colors.greenAccent
        : (item.seeders > 0 ? Colors.amberAccent : Colors.redAccent);
    final isMagnet =
        item.magnetOrTorrent.toLowerCase().startsWith('magnet:?');

    return NavySectionCard(
      padding: const EdgeInsets.all(14),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.center,
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  item.title,
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(
                    color: kTextPrimary,
                    fontSize: 14,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                const SizedBox(height: 6),
                Wrap(
                  spacing: 10,
                  runSpacing: 4,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    Container(
                      padding: const EdgeInsets.symmetric(
                          horizontal: 8, vertical: 3),
                      decoration: BoxDecoration(
                        color: seedColor.withValues(alpha: 0.14),
                        borderRadius: BorderRadius.circular(8),
                        border:
                            Border.all(color: seedColor.withValues(alpha: 0.5)),
                      ),
                      child: Text(
                        'S: ${item.seeders}  •  P: ${item.leechers}',
                        style: TextStyle(
                          color: seedColor,
                          fontSize: 11.5,
                          fontWeight: FontWeight.w700,
                        ),
                      ),
                    ),
                    if (item.sizeBytes > 0)
                      Text(
                        formatBytes(item.sizeBytes),
                        style: const TextStyle(
                            color: kAccentGlow,
                            fontSize: 12,
                            fontWeight: FontWeight.w600),
                      ),
                    NavyTagChip(label: item.providerName, color: kPrimaryColor),
                    if (item.category.isNotEmpty)
                      Text(
                        item.category,
                        style: const TextStyle(
                            color: kTextSecondary, fontSize: 11.5),
                      ),
                    if (item.pubDate.isNotEmpty)
                      Text(
                        item.pubDate,
                        style: const TextStyle(
                            color: kTextSecondary, fontSize: 11.5),
                      ),
                  ],
                ),
              ],
            ),
          ),
          const SizedBox(width: 12),
          Wrap(
            spacing: 8,
            runSpacing: 6,
            children: [
              ElevatedButton.icon(
                style: ElevatedButton.styleFrom(
                  backgroundColor: kPrimaryColor,
                  foregroundColor: Colors.white,
                  shape: RoundedRectangleBorder(
                    borderRadius: BorderRadius.circular(10),
                  ),
                ),
                onPressed: () => _quickDownload(item),
                icon: const Icon(Icons.download_rounded, size: 17),
                label: Text(l.tr('Pobierz teraz', 'Download now')),
              ),
              OutlinedButton(
                style: OutlinedButton.styleFrom(
                  foregroundColor: kTextPrimary,
                  side: const BorderSide(color: kBorderColor),
                ),
                onPressed: () => showAddTorrentDialog(
                  context,
                  widget.controller,
                  prefilledMagnet: isMagnet ? item.magnetOrTorrent : null,
                  prefilledTorrentPath: isMagnet ? null : item.magnetOrTorrent,
                ),
                child: Text(l.tr('Wybierz pliki', 'Choose files')),
              ),
              IconButton(
                tooltip: l.tr('Kopiuj link magnet', 'Copy link'),
                onPressed: () {
                  Clipboard.setData(
                      ClipboardData(text: item.magnetOrTorrent));
                  ScaffoldMessenger.of(context).showSnackBar(
                    SnackBar(
                      content: Text(l.tr('Skopiowano link do schowka.',
                          'Link copied to clipboard.')),
                    ),
                  );
                },
                icon: const Icon(Icons.copy_rounded,
                    size: 18, color: kAccentGlow),
              ),
            ],
          ),
        ],
      ),
    );
  }
}
