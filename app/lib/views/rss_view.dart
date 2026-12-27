import 'package:flutter/material.dart';

import '../state/app_controller.dart';
import '../theme.dart';
import '../widgets/common_widgets.dart';

class RssView extends StatefulWidget {
  final AppController controller;

  const RssView({super.key, required this.controller});

  @override
  State<RssView> createState() => _RssViewState();
}

class _RssViewState extends State<RssView> {
  final TextEditingController _feedUrlCtrl = TextEditingController();
  final TextEditingController _feedNameCtrl = TextEditingController();
  final TextEditingController _ruleNameCtrl = TextEditingController();
  final TextEditingController _containsCtrl = TextEditingController();
  final TextEditingController _regexCtrl = TextEditingController();
  final TextEditingController _notContainsCtrl = TextEditingController();

  String _ruleCategory = '';
  String? _ruleFeedId;
  bool _busy = false;
  String? _err;

  @override
  void dispose() {
    _feedUrlCtrl.dispose();
    _feedNameCtrl.dispose();
    _ruleNameCtrl.dispose();
    _containsCtrl.dispose();
    _regexCtrl.dispose();
    _notContainsCtrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final l = widget.controller.l10n;
    final rss = widget.controller.rssState;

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
                  l.rssTitle,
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
                onPressed: _busy
                    ? null
                    : () async {
                        setState(() => _busy = true);
                        try {
                          await widget.controller.refreshRssData();
                        } finally {
                          if (mounted) setState(() => _busy = false);
                        }
                      },
                icon: const Icon(Icons.refresh_rounded, size: 18),
                label: Text(_busy
                    ? l.tr('Odświeżanie...', 'Refreshing...')
                    : l.tr('Sprawdź teraz', 'Refresh feeds')),
              ),
            ],
          ),
          if (_err != null) ...[
            const SizedBox(height: 8),
            Text(_err!, style: const TextStyle(color: Colors.redAccent)),
          ],
          const SizedBox(height: 12),
          Expanded(
            child: ListView(
              children: [
                NavySectionCard(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      NavySectionHeader(
                        icon: Icons.rss_feed_rounded,
                        title: l.tr('Subskrypcje RSS', 'RSS Subscriptions'),
                      ),
                      const SizedBox(height: 12),
                      Wrap(
                        spacing: 10,
                        runSpacing: 10,
                        children: [
                          SizedBox(
                            width: 340,
                            child: TextField(
                              controller: _feedUrlCtrl,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: 'https://example.org/rss.xml',
                                labelText: l.tr('Adres kanału RSS', 'Feed URL'),
                              ),
                            ),
                          ),
                          SizedBox(
                            width: 220,
                            child: TextField(
                              controller: _feedNameCtrl,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: l.tr('Opcjonalna nazwa',
                                    'Optional name'),
                                labelText: l.tr('Nazwa', 'Name'),
                              ),
                            ),
                          ),
                          ElevatedButton(
                            style: ElevatedButton.styleFrom(
                              backgroundColor: kSurfaceActive,
                              foregroundColor: kTextPrimary,
                              padding: const EdgeInsets.symmetric(
                                  horizontal: 16, vertical: 14),
                            ),
                            onPressed: () async {
                              final url = _feedUrlCtrl.text.trim();
                              if (url.isEmpty) return;
                              setState(() => _err = null);
                              try {
                                await widget.controller.daemon.addRssFeed(
                                  url: url,
                                  name: _feedNameCtrl.text.trim(),
                                );
                                _feedUrlCtrl.clear();
                                _feedNameCtrl.clear();
                                await widget.controller.loadRssData();
                              } catch (e) {
                                setState(() => _err = e.toString());
                              }
                            },
                            child: Text(l.tr('Dodaj kanał', 'Add feed')),
                          ),
                        ],
                      ),
                      const SizedBox(height: 14),
                      if (rss.feeds.isEmpty)
                        Text(
                          l.tr('Brak dodanych kanałów RSS.',
                              'No RSS feeds added yet.'),
                          style: const TextStyle(
                              color: kTextSecondary, fontSize: 13),
                        ),
                      for (final f in rss.feeds) ...[
                        Container(
                          margin: const EdgeInsets.only(bottom: 10),
                          padding: const EdgeInsets.all(12),
                          decoration: BoxDecoration(
                            color: kBackgroundColor,
                            borderRadius: BorderRadius.circular(14),
                            border: Border.all(color: kBorderColor),
                          ),
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Row(
                                children: [
                                  Expanded(
                                    child: Text(
                                      '${f.name} (${f.items.length})',
                                      style: const TextStyle(
                                        color: kTextPrimary,
                                        fontSize: 14,
                                        fontWeight: FontWeight.w700,
                                      ),
                                    ),
                                  ),
                                  IconButton(
                                    onPressed: () async {
                                      await widget.controller.daemon
                                          .deleteRssFeed(f.id);
                                      await widget.controller.loadRssData();
                                    },
                                    icon: const Icon(
                                        Icons.delete_outline_rounded,
                                        size: 18,
                                        color: Colors.redAccent),
                                  ),
                                ],
                              ),
                              if (f.lastError != null)
                                Text(
                                  f.lastError!,
                                  style: const TextStyle(
                                      color: Colors.redAccent, fontSize: 12),
                                ),
                              for (final item in f.items.take(10))
                                ListTile(
                                  dense: true,
                                  contentPadding: EdgeInsets.zero,
                                  title: Text(
                                    item.title,
                                    maxLines: 1,
                                    overflow: TextOverflow.ellipsis,
                                    style: const TextStyle(
                                        color: kTextPrimary, fontSize: 12.5),
                                  ),
                                  subtitle: Text(
                                    item.pubDate,
                                    style: const TextStyle(
                                        color: kTextSecondary, fontSize: 11),
                                  ),
                                  trailing: item.downloaded
                                      ? const Icon(Icons.check_circle_rounded,
                                          size: 18, color: Colors.greenAccent)
                                      : IconButton(
                                          tooltip: l.tr('Pobierz', 'Download'),
                                          onPressed: () async {
                                            await widget.controller.daemon
                                                .downloadRssItem(
                                                    item.magnetOrTorrent);
                                            await widget.controller
                                                .loadRssData();
                                          },
                                          icon: const Icon(
                                              Icons.download_rounded,
                                              size: 18,
                                              color: kAccentGlow),
                                        ),
                                ),
                            ],
                          ),
                        ),
                      ],
                    ],
                  ),
                ),
                const SizedBox(height: 14),
                NavySectionCard(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      NavySectionHeader(
                        icon: Icons.auto_awesome_rounded,
                        title: l.tr('Reguły automatycznego pobierania',
                            'Auto-download rules'),
                      ),
                      const SizedBox(height: 12),
                      Wrap(
                        spacing: 10,
                        runSpacing: 10,
                        children: [
                          SizedBox(
                            width: 180,
                            child: TextField(
                              controller: _ruleNameCtrl,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: l.tr('Nazwa reguły', 'Rule name'),
                              ),
                            ),
                          ),
                          SizedBox(
                            width: 210,
                            child: TextField(
                              controller: _containsCtrl,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: l.tr('Zawiera słowa (np. ubuntu 24)',
                                    'Contains keywords'),
                              ),
                            ),
                          ),
                          SizedBox(
                            width: 210,
                            child: TextField(
                              controller: _regexCtrl,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: l.tr('Regex (opcjonalnie)',
                                    'Regex (optional)'),
                              ),
                            ),
                          ),
                          SizedBox(
                            width: 180,
                            child: TextField(
                              controller: _notContainsCtrl,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: l.tr('Wyklucz (np. sample)',
                                    'Exclude keywords'),
                              ),
                            ),
                          ),
                          SizedBox(
                            width: 230,
                            child: DropdownButtonFormField<String>(
                              isExpanded: true,
                              initialValue: _ruleCategory,
                              dropdownColor: kSurfaceColor,
                              style: const TextStyle(
                                  color: kTextPrimary, fontSize: 13),
                              decoration: navyInputDecoration(
                                hintText: l.noCategory,
                              ),
                              items: [
                                DropdownMenuItem(
                                    value: '', child: Text(l.noCategory)),
                                for (final c in widget.controller.categories)
                                  DropdownMenuItem(
                                      value: c.name, child: Text(c.name)),
                              ],
                              onChanged: (v) =>
                                  setState(() => _ruleCategory = v ?? ''),
                            ),
                          ),
                          ElevatedButton(
                            style: ElevatedButton.styleFrom(
                              backgroundColor: kPrimaryColor,
                              foregroundColor: Colors.white,
                              padding: const EdgeInsets.symmetric(
                                  horizontal: 16, vertical: 14),
                            ),
                            onPressed: () async {
                              if (_ruleNameCtrl.text.trim().isEmpty) return;
                              setState(() => _err = null);
                              try {
                                await widget.controller.daemon.addRssRule(
                                  name: _ruleNameCtrl.text.trim(),
                                  feedId: _ruleFeedId,
                                  contains: _containsCtrl.text.trim(),
                                  regexPattern: _regexCtrl.text.trim(),
                                  notContains: _notContainsCtrl.text.trim(),
                                  category: _ruleCategory,
                                );
                                _ruleNameCtrl.clear();
                                _containsCtrl.clear();
                                _regexCtrl.clear();
                                _notContainsCtrl.clear();
                                await widget.controller.loadRssData();
                              } catch (e) {
                                setState(() => _err = e.toString());
                              }
                            },
                            child: Text(l.tr('Dodaj regułę', 'Add rule')),
                          ),
                        ],
                      ),
                      const SizedBox(height: 12),
                      for (final r in rss.rules)
                        Container(
                          margin: const EdgeInsets.only(bottom: 8),
                          padding: const EdgeInsets.symmetric(
                              horizontal: 12, vertical: 8),
                          decoration: BoxDecoration(
                            color: kBackgroundColor,
                            borderRadius: BorderRadius.circular(12),
                            border: Border.all(color: kBorderColor),
                          ),
                          child: Row(
                            children: [
                              Expanded(
                                child: Text(
                                  '${r.name}  •  ${r.contains.isNotEmpty ? r.contains : r.regexPattern}'
                                  '${r.category.isNotEmpty ? " [${r.category}]" : ""}',
                                  style: const TextStyle(
                                      color: kTextPrimary, fontSize: 13),
                                ),
                              ),
                              IconButton(
                                onPressed: () async {
                                  await widget.controller.daemon
                                      .deleteRssRule(r.id);
                                  await widget.controller.loadRssData();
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
              ],
            ),
          ),
        ],
      ),
    );
  }
}
