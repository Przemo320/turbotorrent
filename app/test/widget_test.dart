import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:turbotorrent/l10n/app_localizations.dart';
import 'package:turbotorrent/main.dart';
import 'package:turbotorrent/models.dart';

void main() {
  Future<void> verifyViewport(
    WidgetTester tester,
    Size viewport,
  ) async {
    tester.view.physicalSize = viewport;
    tester.view.devicePixelRatio = 1.0;
    addTearDown(() {
      tester.view.resetPhysicalSize();
      tester.view.resetDevicePixelRatio();
      TurboTorrentApp.localeNotifier.value = const Locale('pl');
    });

    await tester.pumpWidget(const TurboTorrentApp(autoStartDaemon: false));
    await tester.pumpAndSettle(const Duration(seconds: 3));

    expect(tester.takeException(), isNull);
    expect(find.text('Szukaj torrenta...'), findsOneWidget);
    expect(find.text('Brak dodanych torrentów'), findsOneWidget);
    expect(find.text('Wszystkie'), findsOneWidget);
    expect(find.text('Pobierane'), findsOneWidget);
    expect(find.text('Ukończone'), findsOneWidget);
    expect(find.text('Wstrzymane'), findsOneWidget);
    expect(find.text('W kolejce'), findsOneWidget);
    expect(find.text('Pełna prędkość'), findsOneWidget);

    // Otwórz Wyszukiwarkę torrentów + panel źródeł wyszukiwania
    await tester.tap(find.byTooltip('Wyszukiwarka torrentów'));
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(find.text('Wyszukiwarka torrentów'), findsOneWidget);
    await tester.tap(find.text('Źródła wyszukiwania'));
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(find.text('Dodaj źródło'), findsOneWidget);
    expect(find.text('Wykryj Jackett / Prowlarr'), findsOneWidget);
    expect(find.text('Importuj JSON'), findsOneWidget);
    expect(find.text('Eksportuj JSON'), findsOneWidget);
    await tester.tap(find.byIcon(Icons.arrow_back));
    await tester.pumpAndSettle();
    expect(find.text('Szukaj torrenta...'), findsOneWidget);

    // Otwórz Ustawienia + sprawdź nowe sekcje + zmiana języka PL -> EN -> PL
    await tester.tap(find.byTooltip('Ustawienia'));
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
    expect(find.text('Ustawienia'), findsOneWidget);
    expect(find.text('Limity połączeń i prędkości'), findsOneWidget);
    expect(find.text('Harmonogram prędkości'), findsOneWidget);
    expect(find.text('Folder tymczasowy (pobierane)'), findsOneWidget);
    expect(find.text('Bufor zapisu RAM (MB)'), findsOneWidget);
    expect(find.text('Filtr IP'), findsOneWidget);
    expect(find.text('Uruchamiaj z systemem Windows'), findsOneWidget);
    expect(find.text('Po zakończeniu wszystkich pobierań'), findsOneWidget);
    expect(find.text('Automatyczne publiczne trackery'), findsOneWidget);

    await tester.tap(find.text('English'));
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(find.text('Settings'), findsOneWidget);
    expect(find.text('Connection and speed limits'), findsOneWidget);
    expect(find.text('Speed scheduler'), findsOneWidget);

    await tester.tap(find.text('Polski'));
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(find.text('Ustawienia'), findsOneWidget);

    await tester.tap(find.byIcon(Icons.arrow_back));
    await tester.pumpAndSettle();
    expect(find.text('Szukaj torrenta...'), findsOneWidget);

    // Ekran RSS
    await tester.tap(find.byTooltip('Kanały RSS i reguły'));
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(find.text('Kanały RSS i reguły'), findsOneWidget);
    await tester.tap(find.byIcon(Icons.arrow_back));
    await tester.pumpAndSettle();

    // Ekran Diagnostyki
    await tester.tap(find.byTooltip('Diagnostyka'));
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(find.text('Diagnostyka'), findsOneWidget);
    await tester.tap(find.byIcon(Icons.arrow_back));
    await tester.pumpAndSettle();

    // Kreator tworzenia .torrent
    await tester.tap(find.byTooltip('Utwórz plik .torrent'));
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(find.text('Utwórz plik .torrent'), findsOneWidget);
    await tester.tap(find.byIcon(Icons.close_rounded));
    await tester.pumpAndSettle();
  }

  testWidgets('TurboTorrent renders clean navy UI and all views at 1240x800',
      (WidgetTester tester) async {
    await verifyViewport(tester, const Size(1240, 800));
  });

  testWidgets('TurboTorrent renders cleanly at minimum 960x640 window size',
      (WidgetTester tester) async {
    await verifyViewport(tester, const Size(960, 640));
  });

  test('EngineConfig serializes writeCacheMb and localizes fetching_metadata', () {
    final cfg = EngineConfig.fromJson({
      'download_dir': 'C:/Downloads',
      'listen_port': 60000,
      'max_peers_per_torrent': 800,
      'write_cache_mb': 256,
    });
    expect(cfg.writeCacheMb, 256);
    expect(cfg.toJson()['write_cache_mb'], 256);

    final pl = AppLocalizations(const Locale('pl'));
    final en = AppLocalizations(const Locale('en'));
    expect(pl.statusLabel('fetching_metadata'), 'Metadane');
    expect(en.statusLabel('fetching_metadata'), 'Metadata');
  });
}
