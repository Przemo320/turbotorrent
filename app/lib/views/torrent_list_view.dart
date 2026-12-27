import 'package:flutter/material.dart';

import '../state/app_controller.dart';
import '../theme.dart';
import '../widgets/bulk_action_bar.dart';
import '../widgets/dialogs.dart';
import '../widgets/torrent_card.dart';
import 'torrent_details_view.dart';

class TorrentListView extends StatelessWidget {
  final AppController controller;
  final VoidCallback onAddTorrent;

  const TorrentListView({
    super.key,
    required this.controller,
    required this.onAddTorrent,
  });

  @override
  Widget build(BuildContext context) {
    final l = controller.l10n;
    final items = controller.visibleTorrents;
    final selectedSummary = controller.selectedSummary;

    return Column(
      children: [
        BulkActionBar(
          controller: controller,
          onBulkPause: () => controller.daemon.bulkAction(
            ids: controller.selectedIds.toList(),
            action: 'pause',
          ),
          onBulkResume: () => controller.daemon.bulkAction(
            ids: controller.selectedIds.toList(),
            action: 'resume',
          ),
          onBulkQueueTop: () => controller.daemon.bulkAction(
            ids: controller.selectedIds.toList(),
            action: 'queue_top',
          ),
          onBulkQueueBottom: () => controller.daemon.bulkAction(
            ids: controller.selectedIds.toList(),
            action: 'queue_bottom',
          ),
          onBulkCategory: () => showEditCategoryTagsDialog(
            context,
            controller,
            targetIds: controller.selectedIds.toList(),
          ),
          onBulkDelete: () => showDeleteTorrentDialog(
            context,
            controller,
            ids: controller.selectedIds.toList(),
            titleLabel: l.tr(
              'Usunąć ${controller.selectedIds.length} zaznaczone pozycje?',
              'Remove ${controller.selectedIds.length} selected items?',
            ),
          ),
        ),
        Expanded(
          child: Padding(
            padding: const EdgeInsets.fromLTRB(20, 0, 20, 12),
            child: items.isEmpty
                ? _buildEmptyState(context)
                : LayoutBuilder(
                    builder: (context, constraints) {
                      final showSidePanel =
                          selectedSummary != null && constraints.maxWidth >= 820;
                      if (selectedSummary != null && !showSidePanel) {
                        return TorrentDetailsView(
                          controller: controller,
                          summary: selectedSummary,
                          details: controller.selectedDetails,
                        );
                      }
                      return Row(
                        children: [
                          Expanded(
                            flex: showSidePanel ? 5 : 1,
                            child: _buildList(context, items),
                          ),
                          if (showSidePanel) ...[
                            const SizedBox(width: 14),
                            Expanded(
                              flex: 5,
                              child: TorrentDetailsView(
                                controller: controller,
                                summary: selectedSummary,
                                details: controller.selectedDetails,
                              ),
                            ),
                          ],
                        ],
                      );
                    },
                  ),
          ),
        ),
      ],
    );
  }

  Widget _buildList(BuildContext context, List<dynamic> items) {
    final l = controller.l10n;
    return ListView.separated(
      itemCount: items.length,
      separatorBuilder: (_, _) => const SizedBox(height: 10),
      itemBuilder: (context, idx) {
        final t = items[idx];
        return TorrentCard(
          torrent: t,
          categories: controller.categories,
          l10n: l,
          isSelected: controller.selectedIds.contains(t.id),
          isDetailOpen: controller.selectedDetailId == t.id,
          isFavorite: controller.favorites.contains(t.id),
          onTapCard: () => controller.handleCardTap(
            t.id,
            ctrlPressed: isCtrlPressed(),
            shiftPressed: isShiftPressed(),
          ),
          onTogglePause: () {
            if (t.isPaused || t.isError) {
              controller.daemon.resumeTorrent(t.id);
            } else {
              controller.daemon.pauseTorrent(t.id);
            }
          },
          onToggleFavorite: () => controller.toggleFavorite(t.id),
          onForceRecheck: () => controller.daemon.forceRecheck(t.id),
          onMoveStorage: () => showMoveStorageDialog(context, controller, t),
          onOpenFolder: () => controller.openTorrentFolder(t),
          onEditCategoryTags: () => showEditCategoryTagsDialog(
            context,
            controller,
            targetIds: [t.id],
            initialCategory: t.category,
            initialTags: t.tags,
          ),
          onQueueAction: (action) => controller.runQueueAction(t.id, action),
          onDelete: () => showDeleteTorrentDialog(
            context,
            controller,
            ids: [t.id],
            titleLabel: t.name,
          ),
        );
      },
    );
  }

  Widget _buildEmptyState(BuildContext context) {
    final l = controller.l10n;
    return Center(
      child: Container(
        constraints: const BoxConstraints(maxWidth: 460),
        padding: const EdgeInsets.all(28),
        decoration: BoxDecoration(
          color: kSurfaceColor,
          borderRadius: BorderRadius.circular(18),
          border: Border.all(color: kBorderColor),
        ),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Container(
              width: 58,
              height: 58,
              decoration: BoxDecoration(
                color: kSurfaceActive,
                borderRadius: BorderRadius.circular(16),
                border: Border.all(color: kBorderColor),
              ),
              child: const Icon(Icons.bolt_rounded,
                  size: 30, color: kAccentGlow),
            ),
            const SizedBox(height: 14),
            Text(
              l.emptyTorrentsTitle,
              textAlign: TextAlign.center,
              style: const TextStyle(
                color: kTextPrimary,
                fontSize: 17,
                fontWeight: FontWeight.w700,
              ),
            ),
            const SizedBox(height: 8),
            Text(
              l.emptyTorrentsSubtitle,
              textAlign: TextAlign.center,
              style: const TextStyle(color: kTextSecondary, fontSize: 13),
            ),
            const SizedBox(height: 18),
            ElevatedButton.icon(
              style: ElevatedButton.styleFrom(
                backgroundColor: kPrimaryColor,
                foregroundColor: Colors.white,
                padding:
                    const EdgeInsets.symmetric(horizontal: 18, vertical: 12),
                shape: RoundedRectangleBorder(
                  borderRadius: BorderRadius.circular(12),
                ),
              ),
              onPressed: onAddTorrent,
              icon: const Icon(Icons.add_rounded, size: 19),
              label: Text(l.addTorrentTitle),
            ),
          ],
        ),
      ),
    );
  }
}
