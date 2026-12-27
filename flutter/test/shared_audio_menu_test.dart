import 'package:flutter/material.dart';
import 'package:flutter_hbb/desktop/widgets/shared_audio_menu.dart';
import 'package:flutter_hbb/generated_bridge.dart';
import 'package:flutter_hbb/models/platform_model.dart';
import 'package:flutter_test/flutter_test.dart';

const browser = 'Application: browser.exe [11:100]';
const game = 'Application: game.exe [22:200]';

class _Binding extends Fake implements RustdeskImpl {
  String current = browser;
  List<String> sources = [browser, game];

  @override
  String translate({required String name, required String locale, dynamic hint}) => name;

  @override
  bool mainAudioSupportLoopback({dynamic hint}) => true;

  @override
  Future<List<String>> mainGetSoundInputs({dynamic hint}) async => sources;

  @override
  Future<String> mainGetOption({required String key, dynamic hint}) async => current;

  @override
  Future<void> mainSetOption({required String key, required String value, dynamic hint}) async {
    expect(key, 'audio-input');
    current = value;
  }
}

void main() {
  late _Binding binding;
  setUp(() {
    binding = _Binding();
    platformFFI.setBindingForTesting(binding);
  });

  testWidgets('shared audio switches sources and refreshes apps on reopening', (tester) async {
    await tester.pumpWidget(const MaterialApp(home: Scaffold(body: SharedAudioMenu())));
    await tester.tap(find.byType(OutlinedButton));
    await tester.pumpAndSettle();
    expect(find.text('All connected viewers'), findsOneWidget);
    expect(find.text('browser.exe (11)'), findsOneWidget);
    await tester.tap(find.text('game.exe (22)'));
    await tester.pumpAndSettle();
    expect(binding.current, game);

    binding.sources = [game, 'Application: new-app.exe [33:300]'];
    await tester.tap(find.byType(OutlinedButton));
    await tester.pumpAndSettle();
    expect(find.text('new-app.exe (33)'), findsOneWidget);
    expect(find.text('browser.exe (11)'), findsNothing);
    await tester.tap(find.text('System Sound'));
    await tester.pumpAndSettle();
    expect(binding.current, isEmpty);
  });

  testWidgets('shared audio is unavailable while a voice call owns the source', (tester) async {
    await tester.pumpWidget(const MaterialApp(
        home: Scaffold(body: SharedAudioMenu(enabled: false))));
    await tester.tap(find.byType(OutlinedButton), warnIfMissed: false);
    await tester.pumpAndSettle();
    expect(find.text('All connected viewers'), findsNothing);
    expect(binding.current, browser);
  });
}
