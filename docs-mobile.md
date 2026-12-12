# Interface mobile do Enki (Android)

Como o app Android é montado: layout, entrada por toque, integração do egui,
editor de mundo/natureza e o que ainda falta. O README resume; aqui está o
detalhe.

## Visão geral

O app é o mesmo `App` do desktop (`src/app.rs`), rodando dentro da
`NativeActivity` do winit. A interface é **mobile first**: abre andando em
primeira pessoa e todos os controles são por toque.

| arquivo | papel |
|---|---|
| `src/app.rs` | laço do app, integração com o HUD, movimento (teclado + toque), render dividido |
| `src/hud.rs` | HUD do jogo (joystick/botões), editor (abas Mundo/Natureza) e roteamento de toques |
| `src/egui_painter.rs` | desenho das malhas do egui no wgpu 31 (o `egui-wgpu` oficial exige o wgpu 30) |
| `src/egui.wgsl` | shader do painter (posição em pontos, cor sRGBA premultiplicada) |
| `src/render.rs` | `render_rect` (viewport) e `set_plant`/`render_plant` (preview da planta) |
| `src/terrain/tuning.rs` | `replace`: troca o tuning em uso sem reiniciar o processo |
| `android/` | projeto Gradle (manifest, `cargo ndk`, empacotamento do `.so`) |
| `examples/egui_paint.rs` | desenha uma UI do egui offscreen para conferir o painter/fonte sem aparelho |

O módulo `hud` só existe no alvo Android (`#[cfg(target_os = "android")]`): o
desktop continua com teclado e mouse.

## Layout

Tudo é calculado em **pontos** (pixels físicos / `pixels_per_point`) a partir do
tamanho da tela, então escala com a densidade e a resolução do aparelho.

Orientação:

- **jogo**: paisagem, travada (`sensorLandscape` no manifest; em runtime
  `SCREEN_ORIENTATION_SENSOR_LANDSCAPE`);
- **editor**: retrato (`SCREEN_ORIENTATION_SENSOR_PORTRAIT`), com o esquema
  metade-metade (mostrador em cima, painel embaixo).

A troca acontece quando o editor abre/fecha (`Hud::editor_changed` →
`set_orientation` em `app.rs`, que chama `Activity.setRequestedOrientation` por
JNI). O `configChanges` do manifest inclui `orientation|screenSize|screenLayout`,
então a rotação não recria a activity: o app só recebe `Resized` e reconfigura a
superfície. Por isso o estado (mundo gerado, planta do preview, rascunho dos
sliders) sobrevive à troca.

### Modo jogo (editor fechado)

```
+---------------------------------------------------+
|                                          [Editor] |
|                                                   |
|                                                   |
|                                             [Voar]|
|  (joystick)                              [Abaixar][Pular]|
+---------------------------------------------------+
```

- **joystick**: canto inferior esquerdo; raio `clamp(14% da altura, 60, 110)`
  pontos; botão central com raio de `36%` do raio do joystick.
- **botões**: à direita, `clamp(16% da largura, 90, 130)` ×
  `clamp(12% da altura, 56, 80)` pontos, em dois andares (`Voar` em cima;
  `Abaixar` e `Pular` embaixo).
- **Editor**: retângulo de 100×44 pontos no alto à direita.

Os rótulos mudam com o modo: andando `Voar`/`Pular`/`Abaixar`; voando
`Andar`/`Subir`/`Descer`.

### Modo editor

Metade de cima = mostrador (o render 3D), metade de baixo = painel do egui:

- **Mundo**: cada grupo de parâmetros (`tuning::specs()`) vira uma seção
  recolhível com um slider por chave. Botões `Aplicar e gerar mundo` e
  `Voltar aos padrões`.
- Acima das abas, o slider **velocidade** (0,5x..20x, padrão 5x) multiplica a
  velocidade de andar e voar; o joystick continua analógico.
- **Natureza**: seletor de espécie (só plantas, sem animais), slider de idade
  (1..120 anos) e o texto com altura/triângulos da última planta gerada.

No modo editor a cena 3D é desenhada só na metade de cima
(`Renderer::render_rect` com viewport); o painel cobre a de baixo.

## Entrada por toque

No **modo jogo** os toques são lidos direto do winit
(`WindowEvent::Touch`), não do egui: o egui tem um único ponteiro e o jogo
precisa do joystick (um dedo) e do arrasto para virar (outro dedo) ao mesmo
tempo. Cada toque é identificado pelo `id` do dedo:

| onde começa o toque | vira |
|---|---|
| botões | botão segurado (o `id` guarda o estado) |
| área do joystick | joystick; o deslocamento é limitado ao raio e normalizado |
| qualquer outro lugar | arrasto de câmera: o delta em pontos vira `yaw`/`pitch` (0,006 rad por ponto), com `pitch` preso em ±1,45 rad |

- O pulo é de **impulso**: `jump_edge` marca o toque no botão e é consumido no
  quadro seguinte (um toque curto entre dois quadros não se perde).
- `Voar`/`Andar` alterna no **toque** do botão.
- Ao abrir o editor, `release_all()` solta joystick, botões e arrasto: os dedos
  que ainda estiverem na tela passam a ir para o egui e o HUD não fica "preso".

No **modo editor** todos os eventos vão para o `egui_winit::State`, que
converte toque/teclado/mouse em eventos do egui.

No desktop nada mudou: teclado e mouse seguem pelo caminho antigo, e o HUD só
é criado no Android.

## egui sem egui-wgpu

O projeto usa **wgpu 31**; o `egui-wgpu` 0.38 ainda depende do **wgpu 30**. Usar
os dois significaria duas cópias do wgpu (tipos incompatíveis, binário maior).

Solução: usar só `egui` (widgets, layout, texto, sliders) + `egui-winit`
(eventos) e escrever o desenho em cima do wgpu que o Enki já tem.

O `egui-winit` é dependência **só do Android** (o HUD só compila lá), com
`default-features = false` (sem clipboard/links). O `egui` precisa da feature
`default_fonts`: as features padrão dele são vazias e sem fonte todo caractere
vira `.notdef` (retângulo).

### O painter (`src/egui_painter.rs`)

- O egui entrega `ClippedPrimitive`s: malhas de triângulos com posição/uv em
  pontos, cor sRGBA premultiplicada e um retângulo de recorte.
- Cada vértice vira `{ pos: vec2, uv: vec2, cor: u32 }` (20 bytes); a cor do
  `Color32` vai empacotada em little-endian e o shader desempacota.
- A textura da fonte (e qualquer textura do egui) é um `ColorImage` RGBA no
  egui 0.38: sobe como `Rgba8Unorm`, com atualizações parciais via
  `ImageDelta::pos`. Texturas liberadas só são removidas **depois** de desenhar
  o quadro (o egui pode liberar uma textura no mesmo quadro do último uso).
- O blend é premultiplicado (`One`, `OneMinusSrcAlpha`) e o fragmento devolve
  cor linear: a superfície é sRGB e o hardware converte na escrita.
- Os buffers de vértices e índices são reaproveitados entre quadros (crescem
  quando preciso), e cada draw usa o scissor do recorte do egui, convertido para
  pixels físicos.

## Tuning em runtime

O gerador lê os parâmetros por `tuning::tun()`, que antes vinha de um
`OnceLock` (imutável depois do início). Para o editor poder aplicar mudanças sem
reiniciar o app, `tun()` agora lê de um `AtomicPtr<Tuning>`:

- `replace(t)` publica um novo `Tuning` com `Acquire`/`AcqRel`;
- o valor antigo **nunca é liberado**: quem estiver lendo em outra thread vê
  sempre memória válida (a troca é rara, o vazamento é desprezível);
- `tun()` no caminho quente continua sendo um único load atômico.

`Aplicar e gerar mundo` chama `replace` com o rascunho dos sliders e gera o
mundo numa thread; quando termina, o app troca o `Arc<World>` e reconstrói a
malha (`poll_regen`). O botão mostra um spinner enquanto gera (`busy`).

## Preview da planta

Na aba Natureza a planta é gerada em memória com o mesmo código do
`enki plant` (`tree::grow` + `bake_tufts`) e sobe para a GPU com
`Renderer::set_plant`:

- cada triângulo vira um vértice do formato do terreno (`Tv`: posição, normal e
  cor), marrom para madeira e verde para folhagem (a divisão vem de
  `Grown.wood`);
- o desenho reaproveita o **pipeline do terreno** com uma câmera orbitando o
  modelo (`render_plant`), e o céu procedural de fundo;
- a órbita gira sozinha (0,4 rad/s).

## Render dividido

`Renderer::render` continua desenhando a tela toda. `render_rect` é igual, mas
recebe um retângulo e chama `set_viewport`: é o que permite o mostrador na
metade de cima com o aspecto correto da câmera.

## Como testar

```bash
# compilar para os alvos Android (sem SDK/NDK)
cargo check --lib --features render --target aarch64-linux-android
cargo check --lib --features render --target x86_64-linux-android

# APK (precisa de SDK + NDK)
cd android && ./gradlew assembleDebug

# logcat do aparelho
adb logcat -s enki RustStdoutStderr

# o painter sozinho, sem aparelho: desenha uma UI de exemplo num alvo
# offscreen e grava /tmp/opencode/egui_paint.ppm (PPP=2.75 simula a densidade
# do celular, LINEAR=1 um alvo sem sRGB, ATLAS=1 grava o atlas da fonte)
cargo run --release --example egui_paint
```

Teste visual em aparelho/emulador: joystick andando nas quatro direções,
arrastar virando (sem inverter), pular/abaixar, alternar voar,
abrir o editor, mexer num slider, `Aplicar e gerar mundo`, trocar de aba,
mudar espécie/idade.

## Como estender

- **Parâmetro novo do tuning**: declare o campo em `Tuning`, a doc, o valor
  padrão e o `Spec` em `specs()` (mais o braço no `get`/`set`). Ele aparece
  sozinho no editor, agrupado pelo `group`.
- **Espécie nova**: registre em `scatter::SPECIES`; se for planta (não animal)
  aparece sozinha no seletor da natureza.
- **Botão novo do HUD**: defina o retângulo em `game_hud`, guarde o estado no
  `Hud` e trate no `touch_start`/`touch_end` (o `held` usa o id do dedo).
  Se a ação mexer no mundo/render, devolva-a em `Actions` e trate no app.

## Limitações e próximos passos

- No editor o egui usa um dedo só, e o preview da metade de cima não gira por
  toque (só o auto-giro da planta).
- Sliders têm faixa heurística `0..2×padrão` (o slider não alcança valores
  negativos nem muito além do padrão); o tuning não é salvo entre execuções.
- O slider de velocidade vale no quadro seguinte (a UI roda depois do
  movimento).
- O mundo no Android é gerado inteiro em memória (256 células), sem streaming
  e sem cache em disco; a conexão com o servidor Temenanki ainda não existe no
  celular.
- Props ainda não têm LOD (custa no vertex shader em aparelhos fracos).
- O APK é `assembleDebug` (assinado para teste, não para a Play Store).
