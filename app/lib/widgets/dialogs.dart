import 'package:file_picker/file_picker.dart';
import 'package:flutter/material.dart';

import '../models.dart';
import '../state/app_controller.dart';
import '../theme.dart';
import 'common_widgets.dart';

Future<void> showAddTorrentDialog(
  BuildContext context,
  AppController controller, {
  String? prefilledTorrentPath,
  String? prefilledMagnet,
}) async {
  final l = controller.l10n;
  final pathCtrl = TextEditingController(text: prefilledTorrentPath ?? '');
  final magnetCtrl = TextEditingController(text: prefilledMagnet ?? '');
  final dirCtrl =
      TextEditingController(text: controller.config?.downloadDir ?? '');
  final tagsCtrl = TextEditingController();

  String selectedCategory = '';
  bool sequential = false;
  bool loadingPreview = false;
  bool submitting = false;
  bool autoPreviewTriggered = false;
  String? errorText;
  TorrentPreview? preview;
  final Set<int> selectedIndices = {};

  Future<void> loadPreview(StateSetter setModalState, String path) async {
    if (path.trim().isEmpty || !controller.enableDaemon) return;
    setModalState(() {
      loadingPreview = true;
      errorText = null;
    });
    try {
      final p = await controller.daemon.previewTorrent(path);
      setModalState(() {
        preview = p;
        selectedIndices
          ..clear()
          ..addAll(p.files.map((f) => f.index));
      });
    } catch (e) {
      setModalState(() {
        errorText = e.toString().replaceFirst('Exception: ', '');
      });
    } finally {
      setModalState(() => loadingPreview = false);
    }
  }

  try {
    await showDialog<void>(
      context: context,
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, setModalState) {
          if (!autoPreviewTriggered &&
              (prefilledTorrentPath?.trim().isNotEmpty ?? false)) {
            autoPreviewTriggered = true;
            WidgetsBinding.instance.addPostFrameCallback((_) {
              if (ctx.mounted) {
                loadPreview(setModalState, prefilledTorrentPath!.trim());
              }
            });
          }
          return Dialog(
          backgroundColor: kSurfaceColor,
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(18),
            side: const BorderSide(color: kBorderColor, width: 1.5),
          ),
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 560, maxHeight: 680),
            child: Padding(
              padding: const EdgeInsets.all(20),
              child: SingleChildScrollView(
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Row(
                      children: [
                        const Icon(Icons.add_circle_outline_rounded,
                            color: kAccentGlow),
                        const SizedBox(width: 10),
                        Expanded(
                          child: Text(
                            l.addTorrentTitle,
                            style: const TextStyle(
                              color: kTextPrimary,
                              fontSize: 17,
                              fontWeight: FontWeight.w700,
                            ),
                          ),
                        ),
                        IconButton(
                          onPressed: () => Navigator.of(ctx).pop(),
                          icon: const Icon(Icons.close_rounded,
                              color: kTextSecondary),
                        ),
                      ],
                    ),
                    const SizedBox(height: 14),
                    Row(
                      children: [
                        Expanded(
                          child: TextField(
                            controller: pathCtrl,
                            style: const TextStyle(
                                color: kTextPrimary, fontSize: 13),
                            decoration: navyInputDecoration(
                              hintText: l.tr('Ścieżka pliku .torrent',
                                  'Path to .torrent file'),
                              labelText: l.tr('Plik .torrent', '.torrent file'),
                            ),
                            onChanged: (v) {
                              if (v.trim().toLowerCase().endsWith('.torrent')) {
                                loadPreview(setModalState, v);
                              }
                            },
                          ),
                        ),
                        const SizedBox(width: 8),
                        ElevatedButton.icon(
                          style: ElevatedButton.styleFrom(
                            backgroundColor: kSurfaceActive,
                            foregroundColor: kTextPrimary,
                            padding: const EdgeInsets.symmetric(
                                horizontal: 12, vertical: 13),
                            shape: RoundedRectangleBorder(
                              borderRadius: BorderRadius.circular(12),
                              side: const BorderSide(color: kBorderColor),
                            ),
                          ),
                          onPressed: () async {
                            final picked = await FilePicker.platform.pickFiles(
                              allowedExtensions: const ['torrent'],
                            );
                            final p = picked?.files.firstOrNull?.path;
                            if (p != null && p.isNotEmpty) {
                              pathCtrl.text = p;
                              await loadPreview(setModalState, p);
                            }
                          },
                          icon: const Icon(Icons.folder_open_rounded, size: 17),
                          label: Text(l.tr('Wybierz', 'Browse')),
                        ),
                      ],
                    ),
                    const SizedBox(height: 12),
                    TextField(
                      controller: magnetCtrl,
                      style: const TextStyle(color: kTextPrimary, fontSize: 13),
                      decoration: navyInputDecoration(
                        hintText: 'magnet:?xt=urn:btih:...',
                        labelText: l.tr('Lub link magnet', 'Or magnet link'),
                        prefixIcon: Icons.link_rounded,
                      ),
                    ),
                    const SizedBox(height: 12),
                    Row(
                      children: [
                        Expanded(
                          child: TextField(
                            controller: dirCtrl,
                            style: const TextStyle(
                                color: kTextPrimary, fontSize: 13),
                            decoration: navyInputDecoration(
                              hintText: l.tr('Domyślny folder pobierania',
                                  'Default download folder'),
                              labelText: l.tr('Zapisz w folderze', 'Save to'),
                            ),
                          ),
                        ),
                        const SizedBox(width: 8),
                        ElevatedButton(
                          style: ElevatedButton.styleFrom(
                            backgroundColor: kSurfaceActive,
                            foregroundColor: kTextPrimary,
                            padding: const EdgeInsets.symmetric(
                                horizontal: 12, vertical: 13),
                            shape: RoundedRectangleBorder(
                              borderRadius: BorderRadius.circular(12),
                              side: const BorderSide(color: kBorderColor),
                            ),
                          ),
                          onPressed: () async {
                            final dir =
                                await FilePicker.platform.getDirectoryPath();
                            if (dir != null && dir.isNotEmpty) {
                              setModalState(() => dirCtrl.text = dir);
                            }
                          },
                          child: Text(l.tr('Folder', 'Folder')),
                        ),
                      ],
                    ),
                    const SizedBox(height: 12),
                    Row(
                      children: [
                        Expanded(
                          child: DropdownButtonFormField<String>(
                            isExpanded: true,
                            initialValue: selectedCategory,
                            dropdownColor: kSurfaceColor,
                            style: const TextStyle(
                                color: kTextPrimary, fontSize: 13),
                            decoration: navyInputDecoration(
                              hintText: l.noCategory,
                              labelText: l.tr('Kategoria', 'Category'),
                            ),
                            items: [
                              DropdownMenuItem(
                                value: '',
                                child: Text(l.noCategory),
                              ),
                              for (final cat in controller.categories)
                                DropdownMenuItem(
                                  value: cat.name,
                                  child: Text(cat.name),
                                ),
                            ],
                            onChanged: (val) {
                              setModalState(() {
                                selectedCategory = val ?? '';
                                if (selectedCategory.isNotEmpty) {
                                  final match = controller.categories
                                      .where((c) => c.name == selectedCategory)
                                      .firstOrNull;
                                  if (match != null &&
                                      match.downloadDir.trim().isNotEmpty) {
                                    dirCtrl.text = match.downloadDir;
                                  }
                                }
                              });
                            },
                          ),
                        ),
                        const SizedBox(width: 10),
                        Expanded(
                          child: TextField(
                            controller: tagsCtrl,
                            style: const TextStyle(
                                color: kTextPrimary, fontSize: 13),
                            decoration: navyInputDecoration(
                              hintText: l.tr('np. linux, iso', 'e.g. linux, iso'),
                              labelText: l.tr('Tagi (po przecinku)',
                                  'Tags (comma-separated)'),
                            ),
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: 10),
                    CheckboxListTile(
                      contentPadding: EdgeInsets.zero,
                      activeColor: kPrimaryColor,
                      value: sequential,
                      onChanged: (v) =>
                          setModalState(() => sequential = v ?? false),
                      title: Text(
                        l.tr('Pobieraj po kolei (podgląd wideo w trakcie)',
                            'Download sequentially (streaming preview)'),
                        style: const TextStyle(
                            color: kTextPrimary, fontSize: 13),
                      ),
                    ),
                    if (loadingPreview)
                      const Padding(
                        padding: EdgeInsets.symmetric(vertical: 8),
                        child: LinearProgressIndicator(
                          backgroundColor: kBackgroundColor,
                          color: kPrimaryColor,
                        ),
                      ),
                    if (preview != null && preview!.files.isNotEmpty) ...[
                      const SizedBox(height: 8),
                      Text(
                        '${preview!.name} • ${formatBytes(preview!.totalBytes)}',
                        style: const TextStyle(
                          color: kAccentGlow,
                          fontSize: 12.5,
                          fontWeight: FontWeight.w700,
                        ),
                      ),
                      const SizedBox(height: 6),
                      ConstrainedBox(
                        constraints: const BoxConstraints(maxHeight: 160),
                        child: ListView.builder(
                          shrinkWrap: true,
                          itemCount: preview!.files.length,
                          itemBuilder: (_, idx) {
                            final f = preview!.files[idx];
                            return CheckboxListTile(
                              dense: true,
                              contentPadding: EdgeInsets.zero,
                              activeColor: kPrimaryColor,
                              value: selectedIndices.contains(f.index),
                              onChanged: (checked) {
                                setModalState(() {
                                  if (checked == true) {
                                    selectedIndices.add(f.index);
                                  } else {
                                    selectedIndices.remove(f.index);
                                  }
                                });
                              },
                              title: Text(
                                f.path,
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: const TextStyle(
                                    color: kTextPrimary, fontSize: 12),
                              ),
                              subtitle: Text(
                                formatBytes(f.length),
                                style: const TextStyle(
                                    color: kTextSecondary, fontSize: 11),
                              ),
                            );
                          },
                        ),
                      ),
                    ],
                    if (errorText != null) ...[
                      const SizedBox(height: 8),
                      Text(
                        errorText!,
                        style: const TextStyle(
                            color: Colors.redAccent, fontSize: 12.5),
                      ),
                    ],
                    const SizedBox(height: 14),
                    Row(
                      mainAxisAlignment: MainAxisAlignment.end,
                      children: [
                        TextButton(
                          onPressed: () => Navigator.of(ctx).pop(),
                          child: Text(l.tr('Anuluj', 'Cancel')),
                        ),
                        const SizedBox(width: 8),
                        ElevatedButton(
                          style: ElevatedButton.styleFrom(
                            backgroundColor: kPrimaryColor,
                            foregroundColor: Colors.white,
                            shape: RoundedRectangleBorder(
                              borderRadius: BorderRadius.circular(12),
                            ),
                          ),
                          onPressed: submitting
                              ? null
                              : () async {
                                  final tPath = pathCtrl.text.trim();
                                  final mag = magnetCtrl.text.trim();
                                  if (tPath.isEmpty && mag.isEmpty) {
                                    setModalState(() {
                                      errorText = l.tr(
                                        'Wybierz plik .torrent lub wklej link magnet.',
                                        'Choose a .torrent file or paste a magnet link.',
                                      );
                                    });
                                    return;
                                  }
                                  setModalState(() {
                                    submitting = true;
                                    errorText = null;
                                  });
                                  try {
                                    final tags = tagsCtrl.text
                                        .split(',')
                                        .map((s) => s.trim())
                                        .where((s) => s.isNotEmpty)
                                        .toList();
                                    await controller.daemon.addTorrent(
                                      torrentPath:
                                          tPath.isNotEmpty ? tPath : null,
                                      magnetUri: mag.isNotEmpty ? mag : null,
                                      downloadDir:
                                          dirCtrl.text.trim().isNotEmpty
                                              ? dirCtrl.text.trim()
                                              : null,
                                      selectedFiles: preview != null
                                          ? selectedIndices.toList()
                                          : null,
                                      sequential: sequential,
                                      category: selectedCategory.isNotEmpty
                                          ? selectedCategory
                                          : null,
                                      tags: tags,
                                    );
                                    if (ctx.mounted) Navigator.of(ctx).pop();
                                  } catch (e) {
                                    setModalState(() {
                                      submitting = false;
                                      errorText = e
                                          .toString()
                                          .replaceFirst('Exception: ', '');
                                    });
                                  }
                                },
                          child: Text(submitting
                              ? l.tr('Dodawanie...', 'Adding...')
                              : l.tr('Rozpocznij pobieranie', 'Start download')),
                        ),
                      ],
                    ),
                  ],
                ),
              ),
            ),
          ),
        );
      },
    ),
    );
  } finally {
    pathCtrl.dispose();
    magnetCtrl.dispose();
    dirCtrl.dispose();
    tagsCtrl.dispose();
  }
}

Future<void> showCreateTorrentDialog(
  BuildContext context,
  AppController controller,
) async {
  final l = controller.l10n;
  final sourceCtrl = TextEditingController();
  final outputCtrl = TextEditingController();
  final trackersCtrl = TextEditingController(
    text: 'udp://tracker.opentrackr.org:1337/announce',
  );
  final webSeedsCtrl = TextEditingController();
  final commentCtrl = TextEditingController();

  String format = 'hybrid';
  int pieceLength = 0;
  bool isPrivate = false;
  bool startSeeding = true;
  bool busy = false;
  String? statusError;

  try {
    await showDialog<void>(
      context: context,
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, setModalState) {
          return Dialog(
          backgroundColor: kSurfaceColor,
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(18),
            side: const BorderSide(color: kBorderColor, width: 1.5),
          ),
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 560, maxHeight: 700),
            child: Padding(
              padding: const EdgeInsets.all(20),
              child: SingleChildScrollView(
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Row(
                      children: [
                        const Icon(Icons.note_add_outlined,
                            color: kAccentGlow),
                        const SizedBox(width: 10),
                        Expanded(
                          child: Text(
                            l.createTorrentTitle,
                            style: const TextStyle(
                              color: kTextPrimary,
                              fontSize: 17,
                              fontWeight: FontWeight.w700,
                            ),
                          ),
                        ),
                        IconButton(
                          onPressed: () => Navigator.of(ctx).pop(),
                          icon: const Icon(Icons.close_rounded,
                              color: kTextSecondary),
                        ),
                      ],
                    ),
                    const SizedBox(height: 12),
                    Row(
                      children: [
                        Expanded(
                          child: TextField(
                            controller: sourceCtrl,
                            style: const TextStyle(
                                color: kTextPrimary, fontSize: 13),
                            decoration: navyInputDecoration(
                              hintText: l.tr('Folder lub plik źródłowy',
                                  'Source file or folder'),
                              labelText: l.tr('Źródło danych', 'Data source'),
                            ),
                          ),
                        ),
                        const SizedBox(width: 6),
                        OutlinedButton(
                          style: OutlinedButton.styleFrom(
                            foregroundColor: kTextPrimary,
                            side: const BorderSide(color: kBorderColor),
                            padding: const EdgeInsets.symmetric(
                                horizontal: 10, vertical: 13),
                          ),
                          onPressed: () async {
                            final picked =
                                await FilePicker.platform.pickFiles();
                            final p = picked?.files.firstOrNull?.path;
                            if (p != null && p.isNotEmpty) {
                              setModalState(() => sourceCtrl.text = p);
                            }
                          },
                          child: Text(l.tr('Plik', 'File')),
                        ),
                        const SizedBox(width: 6),
                        OutlinedButton(
                          style: OutlinedButton.styleFrom(
                            foregroundColor: kTextPrimary,
                            side: const BorderSide(color: kBorderColor),
                            padding: const EdgeInsets.symmetric(
                                horizontal: 10, vertical: 13),
                          ),
                          onPressed: () async {
                            final d =
                                await FilePicker.platform.getDirectoryPath();
                            if (d != null && d.isNotEmpty) {
                              setModalState(() => sourceCtrl.text = d);
                            }
                          },
                          child: Text(l.tr('Folder', 'Folder')),
                        ),
                      ],
                    ),
                    const SizedBox(height: 12),
                    Row(
                      children: [
                        Expanded(
                          child: TextField(
                            controller: outputCtrl,
                            style: const TextStyle(
                                color: kTextPrimary, fontSize: 13),
                            decoration: navyInputDecoration(
                              hintText: l.tr('Gdzie zapisać .torrent',
                                  'Where to save .torrent'),
                              labelText: l.tr(
                                  'Plik docelowy (.torrent)', 'Output file'),
                            ),
                          ),
                        ),
                        const SizedBox(width: 8),
                        ElevatedButton(
                          style: ElevatedButton.styleFrom(
                            backgroundColor: kSurfaceActive,
                            foregroundColor: kTextPrimary,
                            padding: const EdgeInsets.symmetric(
                                horizontal: 12, vertical: 13),
                            shape: RoundedRectangleBorder(
                              borderRadius: BorderRadius.circular(12),
                              side: const BorderSide(color: kBorderColor),
                            ),
                          ),
                          onPressed: () async {
                            final out = await FilePicker.platform.saveFile(
                              fileName: 'nowy.torrent',
                              allowedExtensions: const ['torrent'],
                            );
                            if (out != null && out.isNotEmpty) {
                              setModalState(() => outputCtrl.text = out);
                            }
                          },
                          child: Text(l.tr('Zapisz jako', 'Save as')),
                        ),
                      ],
                    ),
                    const SizedBox(height: 12),
                    Row(
                      children: [
                        Expanded(
                          child: DropdownButtonFormField<String>(
                            isExpanded: true,
                            initialValue: format,
                            dropdownColor: kSurfaceColor,
                            style: const TextStyle(
                                color: kTextPrimary, fontSize: 13),
                            decoration: navyInputDecoration(
                              hintText: 'hybrid',
                              labelText: l.tr('Format torrenta', 'Format'),
                            ),
                            items: const [
                              DropdownMenuItem(
                                  value: 'v1', child: Text('BitTorrent v1')),
                              DropdownMenuItem(
                                  value: 'v2', child: Text('BitTorrent v2')),
                              DropdownMenuItem(
                                  value: 'hybrid',
                                  child: Text('Hybryda (v1 + v2)')),
                            ],
                            onChanged: (v) =>
                                setModalState(() => format = v ?? 'hybrid'),
                          ),
                        ),
                        const SizedBox(width: 10),
                        Expanded(
                          child: DropdownButtonFormField<int>(
                            isExpanded: true,
                            initialValue: pieceLength,
                            dropdownColor: kSurfaceColor,
                            style: const TextStyle(
                                color: kTextPrimary, fontSize: 13),
                            decoration: navyInputDecoration(
                              hintText: 'Auto',
                              labelText:
                                  l.tr('Rozmiar kawałka', 'Piece size'),
                            ),
                            items: [
                              DropdownMenuItem(
                                  value: 0,
                                  child: Text(l.tr('Automatyczny', 'Auto'))),
                              const DropdownMenuItem(
                                  value: 65536, child: Text('64 KB')),
                              const DropdownMenuItem(
                                  value: 262144, child: Text('256 KB')),
                              const DropdownMenuItem(
                                  value: 1048576, child: Text('1 MB')),
                              const DropdownMenuItem(
                                  value: 4194304, child: Text('4 MB')),
                              const DropdownMenuItem(
                                  value: 16777216, child: Text('16 MB')),
                            ],
                            onChanged: (v) =>
                                setModalState(() => pieceLength = v ?? 0),
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: 12),
                    TextField(
                      controller: trackersCtrl,
                      maxLines: 3,
                      style: const TextStyle(color: kTextPrimary, fontSize: 12.5),
                      decoration: navyInputDecoration(
                        hintText: 'udp://...',
                        labelText: l.tr('Trackery (jeden na linię)',
                            'Trackers (one per line)'),
                      ),
                    ),
                    const SizedBox(height: 10),
                    TextField(
                      controller: webSeedsCtrl,
                      maxLines: 2,
                      style: const TextStyle(color: kTextPrimary, fontSize: 12.5),
                      decoration: navyInputDecoration(
                        hintText: 'https://...',
                        labelText: l.tr('WebSeedy HTTP/HTTPS (opcjonalnie)',
                            'HTTP/HTTPS WebSeeds (optional)'),
                      ),
                    ),
                    const SizedBox(height: 10),
                    TextField(
                      controller: commentCtrl,
                      style: const TextStyle(color: kTextPrimary, fontSize: 13),
                      decoration: navyInputDecoration(
                        hintText: l.tr('Opcjonalny opis', 'Optional comment'),
                        labelText: l.tr('Komentarz', 'Comment'),
                      ),
                    ),
                    const SizedBox(height: 8),
                    CheckboxListTile(
                      dense: true,
                      contentPadding: EdgeInsets.zero,
                      activeColor: kPrimaryColor,
                      value: isPrivate,
                      onChanged: (v) =>
                          setModalState(() => isPrivate = v ?? false),
                      title: Text(
                        l.tr('Prywatny torrent (wyłącza DHT i PEX)',
                            'Private torrent (disables DHT & PEX)'),
                        style: const TextStyle(
                            color: kTextPrimary, fontSize: 13),
                      ),
                    ),
                    CheckboxListTile(
                      dense: true,
                      contentPadding: EdgeInsets.zero,
                      activeColor: kPrimaryColor,
                      value: startSeeding,
                      onChanged: (v) =>
                          setModalState(() => startSeeding = v ?? true),
                      title: Text(
                        l.tr('Od razu rozpocznij udostępnianie',
                            'Start seeding immediately'),
                        style: const TextStyle(
                            color: kTextPrimary, fontSize: 13),
                      ),
                    ),
                    if (statusError != null) ...[
                      const SizedBox(height: 6),
                      Text(
                        statusError!,
                        style: const TextStyle(
                            color: Colors.redAccent, fontSize: 12.5),
                      ),
                    ],
                    const SizedBox(height: 12),
                    Row(
                      mainAxisAlignment: MainAxisAlignment.end,
                      children: [
                        TextButton(
                          onPressed: () => Navigator.of(ctx).pop(),
                          child: Text(l.tr('Anuluj', 'Cancel')),
                        ),
                        const SizedBox(width: 8),
                        ElevatedButton(
                          style: ElevatedButton.styleFrom(
                            backgroundColor: kPrimaryColor,
                            foregroundColor: Colors.white,
                            shape: RoundedRectangleBorder(
                              borderRadius: BorderRadius.circular(12),
                            ),
                          ),
                          onPressed: busy
                              ? null
                              : () async {
                                  if (sourceCtrl.text.trim().isEmpty ||
                                      outputCtrl.text.trim().isEmpty) {
                                    setModalState(() {
                                      statusError = l.tr(
                                        'Podaj źródło danych oraz docelową ścieżkę .torrent.',
                                        'Provide source path and output .torrent path.',
                                      );
                                    });
                                    return;
                                  }
                                  setModalState(() {
                                    busy = true;
                                    statusError = null;
                                  });
                                  try {
                                    final tr = trackersCtrl.text
                                        .split('\n')
                                        .map((s) => s.trim())
                                        .where((s) => s.isNotEmpty)
                                        .toList();
                                    final ws = webSeedsCtrl.text
                                        .split('\n')
                                        .map((s) => s.trim())
                                        .where((s) => s.isNotEmpty)
                                        .toList();
                                    final created =
                                        await controller.daemon.createTorrent(
                                      sourcePath: sourceCtrl.text.trim(),
                                      outputPath: outputCtrl.text.trim(),
                                      format: format,
                                      pieceLength: pieceLength,
                                      trackers: tr,
                                      webSeeds: ws,
                                      comment: commentCtrl.text.trim(),
                                      isPrivate: isPrivate,
                                      startSeeding: startSeeding,
                                    );
                                    if (ctx.mounted) {
                                      Navigator.of(ctx).pop();
                                      ScaffoldMessenger.of(context)
                                          .showSnackBar(
                                        SnackBar(
                                          content: Text(
                                            l.tr(
                                              'Utworzono: ${created.name} (${created.pieceCount} części)',
                                              'Created: ${created.name} (${created.pieceCount} pieces)',
                                            ),
                                          ),
                                        ),
                                      );
                                    }
                                  } catch (e) {
                                    setModalState(() {
                                      busy = false;
                                      statusError = e
                                          .toString()
                                          .replaceFirst('Exception: ', '');
                                    });
                                  }
                                },
                          child: Text(busy
                              ? l.tr('Tworzenie...', 'Creating...')
                              : l.tr('Utwórz .torrent', 'Create .torrent')),
                        ),
                      ],
                    ),
                  ],
                ),
              ),
            ),
          ),
        );
      },
    ),
    );
  } finally {
    sourceCtrl.dispose();
    outputCtrl.dispose();
    trackersCtrl.dispose();
    webSeedsCtrl.dispose();
    commentCtrl.dispose();
  }
}

Future<void> showMoveStorageDialog(
  BuildContext context,
  AppController controller,
  TorrentSummary torrent,
) async {
  final l = controller.l10n;
  final dirCtrl = TextEditingController(text: torrent.downloadDir);
  bool busy = false;
  String? err;

  try {
    await showDialog<void>(
      context: context,
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, setModalState) => AlertDialog(
        backgroundColor: kSurfaceColor,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(16),
          side: const BorderSide(color: kBorderColor),
        ),
        title: Text(
          l.moveStorage,
          style: const TextStyle(color: kTextPrimary, fontSize: 16),
        ),
        content: SizedBox(
          width: 440,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text(
                torrent.name,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: const TextStyle(color: kTextSecondary, fontSize: 12.5),
              ),
              const SizedBox(height: 12),
              Row(
                children: [
                  Expanded(
                    child: TextField(
                      controller: dirCtrl,
                      style:
                          const TextStyle(color: kTextPrimary, fontSize: 13),
                      decoration: navyInputDecoration(
                        hintText: l.tr('Nowy folder docelowy',
                            'New destination folder'),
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
                      final d = await FilePicker.platform.getDirectoryPath();
                      if (d != null && d.isNotEmpty) {
                        setModalState(() => dirCtrl.text = d);
                      }
                    },
                    child: Text(l.tr('Wybierz', 'Browse')),
                  ),
                ],
              ),
              if (err != null) ...[
                const SizedBox(height: 8),
                Text(err!,
                    style:
                        const TextStyle(color: Colors.redAccent, fontSize: 12)),
              ],
            ],
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(),
            child: Text(l.tr('Anuluj', 'Cancel')),
          ),
          ElevatedButton(
            style: ElevatedButton.styleFrom(
              backgroundColor: kPrimaryColor,
              foregroundColor: Colors.white,
            ),
            onPressed: busy
                ? null
                : () async {
                    setModalState(() {
                      busy = true;
                      err = null;
                    });
                    try {
                      await controller.daemon
                          .moveStorage(torrent.id, dirCtrl.text.trim());
                      await controller.refreshSelectedDetails();
                      if (ctx.mounted) Navigator.of(ctx).pop();
                    } catch (e) {
                      setModalState(() {
                        busy = false;
                        err = e.toString().replaceFirst('Exception: ', '');
                      });
                    }
                  },
            child: Text(busy
                ? l.tr('Przenoszenie...', 'Moving...')
                : l.tr('Przenieś', 'Move')),
          ),
        ],
      ),
    ),
    );
  } finally {
    dirCtrl.dispose();
  }
}

Future<void> showEditCategoryTagsDialog(
  BuildContext context,
  AppController controller, {
  required List<String> targetIds,
  String initialCategory = '',
  List<String> initialTags = const [],
}) async {
  final l = controller.l10n;
  String selectedCat =
      controller.categories.any((c) => c.name == initialCategory)
          ? initialCategory
          : '';
  final tagsCtrl = TextEditingController(text: initialTags.join(', '));

  try {
    await showDialog<void>(
      context: context,
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, setModalState) => AlertDialog(
        backgroundColor: kSurfaceColor,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(16),
          side: const BorderSide(color: kBorderColor),
        ),
        title: Text(
          l.tr('Kategoria i tagi', 'Category & tags'),
          style: const TextStyle(color: kTextPrimary, fontSize: 16),
        ),
        content: SizedBox(
          width: 400,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              DropdownButtonFormField<String>(
                isExpanded: true,
                initialValue: selectedCat,
                dropdownColor: kSurfaceColor,
                style: const TextStyle(color: kTextPrimary, fontSize: 13),
                decoration: navyInputDecoration(
                  hintText: l.noCategory,
                  labelText: l.tr('Kategoria', 'Category'),
                ),
                items: [
                  DropdownMenuItem(value: '', child: Text(l.noCategory)),
                  for (final c in controller.categories)
                    DropdownMenuItem(value: c.name, child: Text(c.name)),
                ],
                onChanged: (v) => setModalState(() => selectedCat = v ?? ''),
              ),
              const SizedBox(height: 12),
              TextField(
                controller: tagsCtrl,
                style: const TextStyle(color: kTextPrimary, fontSize: 13),
                decoration: navyInputDecoration(
                  hintText: l.tr('np. seriale, 4k', 'e.g. shows, 4k'),
                  labelText:
                      l.tr('Tagi (po przecinku)', 'Tags (comma-separated)'),
                ),
              ),
            ],
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(),
            child: Text(l.tr('Anuluj', 'Cancel')),
          ),
          ElevatedButton(
            style: ElevatedButton.styleFrom(
              backgroundColor: kPrimaryColor,
              foregroundColor: Colors.white,
            ),
            onPressed: () async {
              try {
                final tags = tagsCtrl.text
                    .split(',')
                    .map((s) => s.trim())
                    .where((s) => s.isNotEmpty)
                    .toList();
                await controller.daemon.bulkAction(
                  ids: targetIds,
                  action: 'set_category',
                  category: selectedCat,
                );
                await controller.daemon.bulkAction(
                  ids: targetIds,
                  action: 'set_tags',
                  tags: tags,
                );
                await controller.refreshSelectedDetails();
                if (ctx.mounted) Navigator.of(ctx).pop();
              } catch (e) {
                if (context.mounted) {
                  ScaffoldMessenger.of(context).showSnackBar(
                    SnackBar(
                      content:
                          Text(e.toString().replaceFirst('Exception: ', '')),
                    ),
                  );
                }
              }
            },
            child: Text(l.tr('Zapisz', 'Save')),
          ),
        ],
      ),
    ),
    );
  } finally {
    tagsCtrl.dispose();
  }
}

Future<void> showDeleteTorrentDialog(
  BuildContext context,
  AppController controller, {
  required List<String> ids,
  required String titleLabel,
}) async {
  final l = controller.l10n;
  bool deleteFiles = false;

  await showDialog<void>(
    context: context,
    builder: (ctx) => StatefulBuilder(
      builder: (ctx, setModalState) => AlertDialog(
        backgroundColor: kSurfaceColor,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(16),
          side: const BorderSide(color: kBorderColor),
        ),
        title: Text(
          l.tr('Usuń z listy', 'Remove from list'),
          style: const TextStyle(color: kTextPrimary, fontSize: 16),
        ),
        content: SizedBox(
          width: 400,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                titleLabel,
                style: const TextStyle(color: kTextSecondary, fontSize: 13),
              ),
              const SizedBox(height: 12),
              CheckboxListTile(
                dense: true,
                contentPadding: EdgeInsets.zero,
                activeColor: Colors.redAccent,
                value: deleteFiles,
                onChanged: (v) => setModalState(() => deleteFiles = v ?? false),
                title: Text(
                  l.tr('Usuń także pobrane pliki z dysku',
                      'Also delete downloaded files from disk'),
                  style: const TextStyle(color: Colors.redAccent, fontSize: 13),
                ),
              ),
            ],
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(),
            child: Text(l.tr('Anuluj', 'Cancel')),
          ),
          ElevatedButton(
            style: ElevatedButton.styleFrom(
              backgroundColor: Colors.redAccent,
              foregroundColor: Colors.white,
            ),
            onPressed: () async {
              try {
                await controller.daemon.bulkAction(
                  ids: ids,
                  action: 'delete',
                  deleteFiles: deleteFiles,
                );
                controller.clearSelection();
                if (ctx.mounted) Navigator.of(ctx).pop();
              } catch (e) {
                if (context.mounted) {
                  ScaffoldMessenger.of(context).showSnackBar(
                    SnackBar(
                      content:
                          Text(e.toString().replaceFirst('Exception: ', '')),
                    ),
                  );
                }
              }
            },
            child: Text(l.tr('Usuń', 'Delete')),
          ),
        ],
      ),
    ),
  );
}
