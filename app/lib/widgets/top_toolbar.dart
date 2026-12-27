import 'package:flutter/material.dart';

import '../state/app_controller.dart';
import '../theme.dart';
import 'common_widgets.dart';

class TopToolbar extends StatelessWidget {
  final AppController controller;
  final TextEditingController searchController;
  final FocusNode searchFocusNode;
  final VoidCallback onAddTorrent;
  final VoidCallback onCreateTorrent;

  const TopToolbar({
    super.key,
    required this.controller,
    required this.searchController,
    required this.searchFocusNode,
    required this.onAddTorrent,
    required this.onCreateTorrent,
  });

  @override
  Widget build(BuildContext context) {
    final l = controller.l10n;
    final tags = controller.allTags;

    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 8, 20, 10),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              InkWell(
                onTap: controller.toggleSpeedMode,
                borderRadius: BorderRadius.circular(14),
                child: AnimatedContainer(
                  duration: const Duration(milliseconds: 160),
                  height: 44,
                  padding: const EdgeInsets.symmetric(horizontal: 14),
                  decoration: BoxDecoration(
                    color: controller.ecoMode
                        ? Colors.amberAccent.withValues(alpha: 0.14)
                        : kSurfaceColor,
                    borderRadius: BorderRadius.circular(14),
                    border: Border.all(
                      color: controller.ecoMode
                          ? Colors.amberAccent
                          : kBorderColor,
                    ),
                  ),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Icon(
                        controller.ecoMode
                            ? Icons.eco_rounded
                            : Icons.bolt_rounded,
                        size: 18,
                        color: controller.ecoMode
                            ? Colors.amberAccent
                            : kAccentGlow,
                      ),
                      const SizedBox(width: 8),
                      Text(
                        controller.ecoMode ? l.speedEco : l.speedFull,
                        style: const TextStyle(
                          color: kTextPrimary,
                          fontSize: 13,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                    ],
                  ),
                ),
              ),
              const SizedBox(width: 10),
              Expanded(
                child: SizedBox(
                  height: 44,
                  child: TextField(
                    controller: searchController,
                    focusNode: searchFocusNode,
                    onChanged: controller.setSearchQuery,
                    style: const TextStyle(color: kTextPrimary, fontSize: 13.5),
                    decoration: navyInputDecoration(
                      hintText: l.searchHint,
                      prefixIcon: Icons.search_rounded,
                      suffixIcon: controller.searchQuery.isNotEmpty
                          ? IconButton(
                              icon: const Icon(
                                Icons.close_rounded,
                                size: 17,
                                color: kTextSecondary,
                              ),
                              onPressed: () {
                                searchController.clear();
                                controller.setSearchQuery('');
                              },
                            )
                          : null,
                    ),
                  ),
                ),
              ),
              const SizedBox(width: 10),
              _ToolbarIconBtn(
                tooltip: l.addTorrentTooltip,
                icon: Icons.add_rounded,
                primary: true,
                onPressed: onAddTorrent,
              ),
              const SizedBox(width: 8),
              _ToolbarIconBtn(
                tooltip: l.createTorrentTitle,
                icon: Icons.note_add_outlined,
                onPressed: onCreateTorrent,
              ),
              const SizedBox(width: 8),
              _ToolbarIconBtn(
                tooltip: l.searchTorrentsTitle,
                icon: Icons.travel_explore_rounded,
                active: controller.screen == AppScreen.search,
                onPressed: () => controller.setScreen(
                  controller.screen == AppScreen.search
                      ? AppScreen.list
                      : AppScreen.search,
                ),
              ),
              const SizedBox(width: 8),
              _ToolbarIconBtn(
                tooltip: l.rssTitle,
                icon: Icons.rss_feed_rounded,
                active: controller.screen == AppScreen.rss,
                onPressed: () => controller.setScreen(
                  controller.screen == AppScreen.rss
                      ? AppScreen.list
                      : AppScreen.rss,
                ),
              ),
              const SizedBox(width: 8),
              _ToolbarIconBtn(
                tooltip: l.diagnosticsTitle,
                icon: Icons.monitor_heart_outlined,
                active: controller.screen == AppScreen.diagnostics,
                onPressed: () => controller.setScreen(
                  controller.screen == AppScreen.diagnostics
                      ? AppScreen.list
                      : AppScreen.diagnostics,
                ),
              ),
              const SizedBox(width: 8),
              _ToolbarIconBtn(
                tooltip: l.settings,
                icon: Icons.tune_rounded,
                active: controller.screen == AppScreen.settings,
                onPressed: () => controller.setScreen(
                  controller.screen == AppScreen.settings
                      ? AppScreen.list
                      : AppScreen.settings,
                ),
              ),
            ],
          ),
          const SizedBox(height: 10),
          Row(
            children: [
              Expanded(
                child: SingleChildScrollView(
                  scrollDirection: Axis.horizontal,
                  child: Row(
                    children: [
                      _FilterPill(
                        label: l.filterAll,
                        count: controller.torrents.length,
                        selected: controller.filter == TorrentFilter.all,
                        onTap: () => controller.setFilter(TorrentFilter.all),
                      ),
                      const SizedBox(width: 8),
                      _FilterPill(
                        label: l.filterDownloading,
                        count: controller.torrents
                            .where((t) => t.isActiveDownload)
                            .length,
                        selected:
                            controller.filter == TorrentFilter.downloading,
                        onTap: () =>
                            controller.setFilter(TorrentFilter.downloading),
                      ),
                      const SizedBox(width: 8),
                      _FilterPill(
                        label: l.filterCompleted,
                        count: controller.torrents
                            .where((t) => t.isCompleted)
                            .length,
                        selected: controller.filter == TorrentFilter.completed,
                        onTap: () =>
                            controller.setFilter(TorrentFilter.completed),
                      ),
                      const SizedBox(width: 8),
                      _FilterPill(
                        label: l.filterPaused,
                        count: controller.torrents
                            .where((t) => t.isPaused || t.isError)
                            .length,
                        selected: controller.filter == TorrentFilter.paused,
                        onTap: () => controller.setFilter(TorrentFilter.paused),
                      ),
                      const SizedBox(width: 8),
                      _FilterPill(
                        label: l.filterQueued,
                        count:
                            controller.torrents.where((t) => t.isQueued).length,
                        selected: controller.filter == TorrentFilter.queued,
                        onTap: () => controller.setFilter(TorrentFilter.queued),
                      ),
                      if (controller.categories.isNotEmpty) ...[
                        const SizedBox(width: 14),
                        Container(width: 1, height: 22, color: kBorderColor),
                        const SizedBox(width: 14),
                        for (final cat in controller.categories) ...[
                          NavyTagChip(
                            label: cat.name,
                            color: colorFromHex(cat.colorHex),
                            selected: controller.categoryFilter == cat.name,
                            onTap: () => controller.setCategoryFilter(cat.name),
                          ),
                          const SizedBox(width: 8),
                        ],
                      ],
                      if (tags.isNotEmpty) ...[
                        const SizedBox(width: 8),
                        for (final tag in tags) ...[
                          NavyTagChip(
                            label: '#$tag',
                            color: kAccentGlow,
                            selected: controller.tagFilter == tag,
                            onTap: () => controller.setTagFilter(tag),
                          ),
                          const SizedBox(width: 6),
                        ],
                      ],
                    ],
                  ),
                ),
              ),
              const SizedBox(width: 10),
              PopupMenuButton<TorrentSortMode>(
                tooltip: l.tr('Kolejność listy', 'Sort list'),
                color: kSurfaceColor,
                shape: RoundedRectangleBorder(
                  borderRadius: BorderRadius.circular(14),
                  side: const BorderSide(color: kBorderColor),
                ),
                initialValue: controller.sortMode,
                onSelected: controller.setSortMode,
                itemBuilder: (_) => [
                  PopupMenuItem(
                    value: TorrentSortMode.queue,
                    child: Text(l.tr('Kolejka', 'Queue order')),
                  ),
                  PopupMenuItem(
                    value: TorrentSortMode.recent,
                    child: Text(l.tr('Ostatnio dodane', 'Recently added')),
                  ),
                  PopupMenuItem(
                    value: TorrentSortMode.speed,
                    child: Text(l.tr('Prędkość pobierania', 'Download speed')),
                  ),
                  PopupMenuItem(
                    value: TorrentSortMode.progress,
                    child: Text(l.tr('Postęp', 'Progress')),
                  ),
                  PopupMenuItem(
                    value: TorrentSortMode.name,
                    child: Text(l.tr('Nazwa', 'Name')),
                  ),
                ],
                child: Container(
                  height: 34,
                  padding: const EdgeInsets.symmetric(horizontal: 10),
                  decoration: BoxDecoration(
                    color: kSurfaceColor,
                    borderRadius: BorderRadius.circular(12),
                    border: Border.all(color: kBorderColor),
                  ),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      const Icon(Icons.sort_rounded,
                          size: 16, color: kAccentGlow),
                      const SizedBox(width: 6),
                      Text(
                        _sortLabel(controller.sortMode, l),
                        style: const TextStyle(
                          color: kTextPrimary,
                          fontSize: 12,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                    ],
                  ),
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }

  String _sortLabel(TorrentSortMode mode, dynamic l) {
    switch (mode) {
      case TorrentSortMode.queue:
        return l.tr('Kolejka', 'Queue') as String;
      case TorrentSortMode.recent:
        return l.tr('Najnowsze', 'Newest') as String;
      case TorrentSortMode.speed:
        return l.tr('Prędkość', 'Speed') as String;
      case TorrentSortMode.progress:
        return l.tr('Postęp', 'Progress') as String;
      case TorrentSortMode.name:
        return l.tr('Nazwa', 'Name') as String;
    }
  }
}

class _ToolbarIconBtn extends StatelessWidget {
  final String tooltip;
  final IconData icon;
  final VoidCallback onPressed;
  final bool primary;
  final bool active;

  const _ToolbarIconBtn({
    required this.tooltip,
    required this.icon,
    required this.onPressed,
    this.primary = false,
    this.active = false,
  });

  @override
  Widget build(BuildContext context) {
    return Tooltip(
      message: tooltip,
      child: InkWell(
        onTap: onPressed,
        borderRadius: BorderRadius.circular(14),
        child: Container(
          width: 44,
          height: 44,
          decoration: BoxDecoration(
            color: primary
                ? kPrimaryColor
                : (active ? kSurfaceActive : kSurfaceColor),
            borderRadius: BorderRadius.circular(14),
            border: Border.all(
              color: primary || active ? kPrimaryColor : kBorderColor,
            ),
          ),
          child: Icon(
            icon,
            size: 20,
            color: primary ? Colors.white : kTextPrimary,
          ),
        ),
      ),
    );
  }
}

class _FilterPill extends StatelessWidget {
  final String label;
  final int count;
  final bool selected;
  final VoidCallback onTap;

  const _FilterPill({
    required this.label,
    required this.count,
    required this.selected,
    required this.onTap,
  });

  @override
  Widget build(BuildContext context) {
    return InkWell(
      onTap: onTap,
      borderRadius: BorderRadius.circular(12),
      child: AnimatedContainer(
        duration: const Duration(milliseconds: 140),
        height: 34,
        padding: const EdgeInsets.symmetric(horizontal: 12),
        decoration: BoxDecoration(
          color: selected ? kSurfaceActive : kSurfaceColor,
          borderRadius: BorderRadius.circular(12),
          border: Border.all(color: selected ? kPrimaryColor : kBorderColor),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(
              label,
              style: TextStyle(
                color: selected ? kTextPrimary : kTextSecondary,
                fontSize: 12.5,
                fontWeight: selected ? FontWeight.w700 : FontWeight.w500,
              ),
            ),
            const SizedBox(width: 6),
            Text(
              '$count',
              style: TextStyle(
                color: selected ? kAccentGlow : kTextSecondary,
                fontSize: 11.5,
                fontWeight: FontWeight.w700,
              ),
            ),
          ],
        ),
      ),
    );
  }
}
