# Enki OWG — Enki Open WorldGenerator

Gerador de mundos abertos em Rust + cena 3D de inspeção (wgpu 31 + winit 0.30,
com interface mobile em egui) + launcher em Java para testar o Enki. Nasceu
como o `worldgen` do Temenanki e hoje é um projeto próprio.
Sem assets: heightmap, água e cores saem só de matemática (hash/Perlin).

Versão estável: **1.2.3** ([versionamento semântico](https://semver.org/lang/pt-BR/)).

Mundo padrão: **disco de terra de ~28,96 km de lado**, 1500² células de geração
(~19 m/célula). A malha 3D é feita em **chunks com LOD**, só dos trechos que a
câmera enxerga.

## Rodar

```bash
cd ~/repo/enki

cargo run --release -- run          # janela 3D (câmera livre ou caminhada)
cargo run --release -- gen          # só gera o mundo e grava no cache
cargo run --release -- map  --out out/   # mapas 2D (biomas/relevo/água)
cargo run --release -- shot --out out/   # captura offscreen (PPM)
```

Opções:

| opção | padrão | o que faz |
|---|---|---|
| `--seed N` | 7 | semente do mundo |
| `--size N` | 1500 | células de geração por lado |
| `--world m` | 28960 | lado do mundo em metros |
| `--sea m` | 0 | nível do mar em metros |
| `--temp C` | 0 | desvio de temperatura em °C (mundo mais quente/frio) |
| `--shape forma` | disco | `disco`, `quadrado`, `retangulo`, `elipse` ou `poligono`; fora da forma o mundo é recortado (sem terreno) |
| `--shape-aspect X` | 1 | proporção largura/altura (retângulo, elipse, polígono) |
| `--shape-sides N` | 6 | lados do polígono (3..12) |
| `--shape-round X` | 0 | arredondamento dos cantos do polígono (0 = vivo, 1 = círculo) |
| `--no-erode` | — | pula as erosões (equivale a `NO_ERODE=1`) |
| `--droplets N` | auto | gotas da erosão hidráulica; 0/omitido = 0,125 × `size²` (1500² → 281 mil) |
| `--river X` | 1 | densidade de rios: >1 baixa o limiar de área e cria mais rios/afluentes; 0,2..8 |
| `--mesh N` | 1024 | vértices por lado da malha no LOD 0 (limitado por `--size`) |
| `--view m` | auto | distância de desenho; auto = 9 km andando, mundo todo voando |
| `--walk` | desligado | começa andando no chão, num ponto seco e plano |
| `--speed m/s` | 8 | velocidade de caminhada |
| `--w` / `--h` | 1600 / 900 | tamanho da janela (`run`) ou da imagem (`shot`) |
| `--cache dir` | `cache` | pasta do cache de mundos |
| `--no-cache` | — | ignora e não grava o cache |
| `--world-file path` | — | carrega exatamente este `.bin`, sem checar equivalência; grade, tamanho e mar vêm do cabeçalho e `--seed/--size/--world/--droplets` não valem |
| `--eye x,y,z --target x,y,z` | — | câmera do `shot` |
| `--set chave=valor` | — | sobrescreve qualquer ajuste fino (repetível); `enki params` lista todos |
| `--connect host:porta` | — | cliente: baixa os chunks do Temenanki server em vez de gerar/carregar o mundo |
| `ENKI_SKY=path.png` | `assets/sky/kenney/Skyboxes/skybox-day.png` | panorama equiretangular do céu (o gradiente procedural é o fallback) |
| `--radius N` | 2 | chunks ao redor do spawn ao conectar |

Cada mundo grava os mapas na própria pasta, com um `info.txt` dos parâmetros:
`out/<mundo>/{biomas,relevo,agua,props}.ppm` e `props.txt` (vegetação e animais
posicionados de forma determinística por `src/terrain/scatter.rs`, com espécies
escolhidas por temperatura, umidade, altitude, inclinação e margem de água;
o cabeçalho do `props.txt` aponta o modelo de cada espécie em `assets/nature/`,
e `props.ppm` desenha os marcadores por tipo: árvore verde, arbusto oliva,
gramínea claro, pedra cinza, animal laranja). A pasta leva o mesmo nome do `.bin` no
cache (`world_s<seed>_n<grade>_d<gotas>_r<rios>_<hash>`), então dá para casar
mapa e mundo pelo nome; a data de cada arquivo aparece no launcher.
Conversão: `magick out/<mundo>/relevo.ppm out/<mundo>/relevo.png`.

Variáveis de ambiente:

- `NO_ERODE=1` pula as erosões (útil para depurar o relevo base).
- `WORLDGEN_SERIAL_ERODE=1` usa a erosão por gotas sequencial (algoritmo antigo).
  O padrão é a versão paralela determinística, que gera um relevo diferente.
- `WORLDGEN_ERODE_THREADS=N` fixa o nº de threads da erosão (serve para conferir
  que o resultado é idêntico; o padrão é `available_parallelism`).
- `WORLDGEN_SIMD=0|scalar|sse4.1|avx2|neon` escolhe o backend SIMD do gerador.
  O padrão detecta em tempo de execução (AVX2, SSE4.1 ou NEON, senão escalar).
  Os kernels vetorizados (difusão não-linear, insolação e box blur) reproduzem a
  **mesma ordem de operações** do escalar, sem FMA nem reassociação, então o
  mundo é **bit a bit idêntico** em qualquer backend.
- `--simd` imprime o backend escolhido no início da geração (o mesmo que
  `[simd] avx2` no log).
- `WORLDGEN_GPU=0` desliga o compute da GPU no clima; `WORLDGEN_GPU=1` ou
  `--gpu` força a tentativa. `--no-gpu` desliga.
- `WORLDGEN_GPU_FORCE=1` aceita o resultado da GPU **sem** conferir contra o CPU
  (muda a chave do cache; o mundo pode divergir do caminho CPU).
- `DBG_TIME=1` imprime o tempo de cada etapa da geração.

A geração roda na CPU e é portátil: não exige AVX2 nem `target-cpu=native`, então
compila e roda em x86-64 baseline (SSE4.1), ARM64 e outras arquiteturas. O SIMD é
**opcional em tempo de execução**: uma máquina sem AVX2/SSE4.1/NEON cai no laço
escalar e produz exatamente o mesmo mundo.

A GPU (wgpu) é usada no render, com shaders WGSL vendor-agnósticos (Vulkan,
Metal, DX12 ou software), e **opcionalmente** no compute dos campos climáticos
(temperatura, umidade e ruído da costa) em `climate.wgsl`. O resultado da GPU é
conferido por amostragem determinística (8192 células) contra o CPU **campo a
campo**; qualquer divergência de último bit mantém aquele campo no CPU. A erosão,
a hidrologia (priority-flood, D-Infinity) e as gotas continuam sequenciais na CPU,
porque não são paralelizáveis sem mudar o resultado. Na prática, drivers de GPU
não garantem o mesmo arredondamento do CPU, então o caminho verificado costuma
cair no CPU — o compute existe, roda e é descartado quando não bate bit a bit.

### Controles na janela

- clique esquerdo: captura o mouse (mouse-look); `Esc` solta (de novo: fecha)
- `W A S D`: mover · `Shift`: correr (3x andando, 6x voando)
- `F`: alterna **andar** (colide com o chão) e **voar** (câmera livre)
- andando: `Space` pula; dentro d'água fica mais lento e, abaixo de ~1,2 m de
  profundidade, nada na superfície
- voando: `Space` / `Ctrl` sobem / descem
- roda do mouse: muda a velocidade (vale nos dois modos)

## Cache do mundo

`generate()` é caro, então `persist.rs` grava o resultado em
`cache/world_s<seed>_n<size>_d<gotas>_r<rios×100>_<hash>.bin`. A chave inclui seed, `--size`,
`--world`, `--sea`, `--temp`, `--droplets`, `--river`, `NO_ERODE` e um **hash de todo o
código em `src/terrain/`** (módulos + shader): editar o gerador invalida o cache sozinho, sem
versão manual. Arquivo truncado ou de outra versão é ignorado e regerado. A
gravação é atômica (arquivo temporário + rename). Leitura e escrita são em
streaming (cada vetor vai direto do/para o arquivo, sem cópia na RAM).

Para usar um `.bin` específico (por exemplo, um mundo gerado por uma versão
anterior do gerador que você quer manter), passe `--world-file caminho.bin`, ou
escolha o arquivo no launcher (painel de configurações, ou "Usar selecionado" na aba Mundos).
Nesse modo nada é regerado: se o arquivo for inválido, o motor aborta com a
causa em vez de gerar outro mundo no lugar.

## Pipeline (`src/terrain/`) — modelo físico

O gerador é dividido em módulos: `mod.rs` (estrutura `World`/`Params` e a
orquestração de `generate`), `noise.rs` (Perlin/fBm), `tectonics.rs`
(flexura, falhas, soerguimento), `relief.rs` (províncias), `erosion.rs`
(Stream Power, difusão, talude, gotas), `hydrology.rs` (priority-flood,
D-Infinity, lagos, rios), `climate.rs` (campos climáticos, insolação,
sombra de chuva), `biomes.rs` (Whittaker e cores), `consts.rs` (ajustes
finos), `util.rs` (RNG, hashes, paralelismo) e `backends/` (`mod.rs` com a
trait `TerrainGenerator`, `cpu.rs`, `simd.rs` e `gpu.rs`).

O relevo é distribuído por **províncias**: 14x14 sítios com jitter e tipo
sorteado por **roleta ponderada** — morros (0,27) e planícies (0,28) dominam,
litoral (0,12), planalto (0,12), montanha (0,13) e bacia (0,08) são raros. Os
3 sítios mais próximos são misturados por IDW com expoente 5 (queda rápida, a
montanha não engole o morro vizinho). Perto da fronteira entre províncias a
altura é puxada para uma média suave (IDW de expoente 2), então níveis
diferentes se conectam em rampa — exceto montanhas acima de metade da
amplitude máxima (`MOUNT_MAX_H`), que mantêm o cume. O perfil da montanha usa uma **sigmoide**
para achatar o cume em platô em vez de agulha; a máscara da cordilheira é
anisotrópica e limiarizada (`smoothstep`) para formar espinhas. Os morros usam
fBm com Hurst menor que o das montanhas e poucas oitavas (superfície lisa).
A persistência obedece a `gain = lacunarity^-H` (H=0,8 montanha, 0,5 warp,
0,45 detalhe, 0,55 morro). Nas montanhas, um ruído de baixa frequência escolhe
o flanco que vira **rampa acessível** (coordenada local esticada) e o oposto,
que fica **penhasco** (coordenada comprimida); o `k` do perfil sigmoide varia
junto, então o cume penhascoso é mais abrupto que o lado da rampa.

1. **Tectônica e macro-relevo** — flexura litostérica resolvida por DFT 1D em
   cada direção (`D·w'''' + Δρ·g·w = q`), soerguimento com decaimento exponencial
   (`dz/dt = U - k·z`) e falhas com deslocamento em degrau, ruído 1D ao longo
   do traço e domain warp severo perto da falha.
2. **Erosão e sedimentação** — Stream Power Law (`E = K·A^m·S^n`, m≈0,5, n=1)
   sobre a área do D-Infinity; difusão não-linear de talude
   (`∂z/∂t = ∇·(D∇z)` com D explodindo acima do ângulo de repouso); erosão por
   partículas com capacidade `C = max(-Δh, ε)·v·w·Kc` e deposição/erosão
   conforme a concentração de sedimento. As gotas rodam em **blocos fixos
   paralelos**: todas leem a mesma base do bloco e os deltas são aplicados na
   ordem fixa dos índices, então o resultado não depende do nº de threads nem
   da máquina (bit-a-bit entre núcleos diferentes).
3. **Hidrologia** — roteamento múltiplo D-Infinity (`wi = Si^p/ΣSj^p`, p=1,4),
   acúmulo de fluxo, vazão `Q ∝ A`, largura `W ∝ Q^0,5` e profundidade de
   Manning `d = (Q·n/(W·√S))^(3/5)`. O comprimento do canal segue a Lei de Hack
   (`L = c·A^0,6`), que controla a amplitude dos meandros. O limiar de área para
   nascer rio é uma **fração da área do mundo** (`RIVER_MIN_FRAC`), então um
   mundo de 12 km tem a mesma densidade relativa de rios que um de 29 km.
4. **Climatologia** — temperatura com lapso adiabático de 6,5 °C/km; sombra de
   chuva por advecção de vapor (`dq/dt + v·∇q = E - P`, com `P ∝ v·∇h` quando
   positivo); insolação por aspecto (`I = I0·n·s`).
5. **Pedologia e biomas** — Whittaker por distância euclidiana em `T×P`, com
   mistura suave entre os centros; Holdridge com biotemperatura
   `Tbio = T/(1 + 0,1·(Tmax-Tmin))`. Os campos de temperatura/umidade usam
   ruído de baixa frequência (≈24–26 km) e a insolação por aspecto é amostrada
   num raio de 4 células, para produzir manchas de bioma grandes e coerentes
   (não é garantido que todos os biomas apareçam num mundo).
6. **Escala** — fBm com Hurst explícito e Lei de Hack no dimensionamento dos rios.

Fora do disco do continente **não há geração de relevo**: o exterior fica em
terra chapada na altura `OUTSIDE_H`, sem ruído, erosão ou rios. As arestas do
mapa deixam de ter relevo gerado.

A drenagem é calculada duas vezes: antes da erosão (para alimentar o Stream
Power) e depois (para lagos e rios finais). Priority-Flood com 8 vizinhos e
desempate por hash fornece a superfície preenchida, a árvore de escoamento e a
ordem de visita; os lagos são medidos antes de escavar os rios. Depois dos
rios, `connect_water` procura em largura o rio mais próximo de cada lago num
raio de **13% do lado do mundo** (`RIVER_LINK_FRAC`; ~1,5 km num mundo de
12 km) e escava um canal com nível d'água interpolado — se o divisor não passar
de `RIVER_LINK_CUT` (110 m), o lago e o rio ficam conectados.

Constantes de ajuste ficam no topo do arquivo: `FLEX_D`, `FLEX_DRHO`,
`FLEX_GAIN`, `UPLIFT_K`, `UPLIFT_GAIN`, `FAULT_COUNT`, `FAULT_W_CELLS`,
`SPL_K`, `SPL_M`, `SPL_N`, `DIFF_D0`, `DIFF_DSLOPE`, `REPOSE_SLOPE`, `DIFF_ITERS`, `KC`,
`MOUNT_MAX_H`, `RELIEF_W`, `RIVER_MIN_FRAC`, `RIVER_LINK_FRAC`, `RIVER_LINK_CUT`,
`EPS_SLOPE`, `DINF_P`, `MANNING_N`, `W_COEFF`, `RAIN_MM_YR`, `HACK_H`,
`LAPSE_C_M`, `T_SPAN_C`, `WIND_X/Z`, `ORO_P`, `INSOL_GAIN`, `H_GAIN_*`.

Saídas por célula (`World`): `height`, `water`, `river`, `temp`, `humid`,
`color`. Consultas de colisão: `ground_at(x, z)` (bilinear) e `water_at(x, z)`.

## Render (`src/render.rs`, `*.wgsl`)

- o mundo fica só na CPU (`Arc<World>`); a GPU recebe **chunks de 64×64 quads**,
  construídos sob demanda (até 24 por quadro) e descartados quando passam de
  700 na memória;
- **5 níveis de LOD** por distância; **saias** escondem as frestas entre LODs;
- **frustum culling** + corte por distância de vista; a névoa acompanha a
  distância, então o corte não aparece;
- água por chunk, onde `water > height` (rios ficam pintados no terreno);
- céu procedural (gradiente, sol, nuvens fBm) e detalhe procedural no fragmento.

## Jar com o motor embutido

O workflow `.github/workflows/build.yml` compila o motor e monta
`EnkiLauncher-<os>-<arch>.jar` com o binário em `native/<os>-<arch>/`
(Linux e Windows). Para rodar (Java 17+):

```bash
java -jar EnkiLauncher-linux-x86_64.jar
```

O launcher extrai o binário para um cache fixo por SHA-256 do conteúdo
(`~/.cache/enki/bin/<sha256>/enki`; no Windows, `%LOCALAPPDATA%\Enki\cache`),
com escrita atômica (tmp + chmod + rename), e o executa como processo filho: o
mundo gerado (que pode ter gigabytes) vive no processo do motor e volta para o
SO quando ele termina, em vez de ficar preso na memória da JVM.

O `cwd` do launcher é resolvido para uma pasta de trabalho explícita: se cair
em `$HOME`, na raiz ou num lugar sem escrita (caso do duplo clique no `.jar`),
usa a pasta de dados do usuário (`~/.local/share/enki`, `%APPDATA%\Enki` ou
`~/Library/Application Support/Enki`). O motor roda com
`.directory(workDir)` fixado, então `cache/` e `out/` nunca somem.

Para conferir onde tudo fica:
`java -jar EnkiLauncher-linux-x86_64.jar --where` e
`java -jar EnkiLauncher-linux-x86_64.jar --extract-bin`.

O motor emite progresso estruturado (`PROGRESS 0.42 erosao`, com flush
imediato) durante a geração; o launcher mostra numa barra de progresso na
barra de status em vez de inundar o console.

`cargo build --release` também gera a biblioteca (`libenki.so` / `enki.dll`)
com a ABI C de `src/native.rs`, para embutir o gerador em outros programas
(FFM/JNI ou qualquer linguagem com C ABI).

## Android (`android/`)

O app Android reaproveita o mesmo gerador e o mesmo render: o ponto de entrada
é `enki::app::android_main` (em `src/app.rs`), empacotado na `cdylib`
(`libenki.so`) e carregado por uma `NativeActivity` do winit. Não há fork do
gerador nem do código de plantas.

Estrutura:

- `src/app.rs` - todo o app (desktop e Android); `mobile_opts()` gera um mundo
  menor (256 células) em memória, sem cache em disco, começando em primeira
  pessoa.
- `src/hud.rs` - HUD de jogo (joystick/botões) e editor de mundo/natureza,
  com o roteamento dos toques.
- `src/egui_painter.rs` + `src/egui.wgsl` - desenho das malhas do egui no wgpu 31.
- `android/` - projeto Gradle: `app/build.gradle.kts` roda `cargo ndk` e copia
  `libenki.so` para `jniLibs/`; `AndroidManifest.xml` declara a `NativeActivity`
  (`android.app.lib_name = enki`), a permissão de Internet (cliente TCP) e a
  orientação paisagem inicial (`sensorLandscape`).

Pré-requisitos (uma vez):

```bash
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk
# Android SDK + NDK, com ANDROID_NDK_HOME definido
```

Build:

```bash
cd android
gradle wrapper            # só na primeira vez (gera o ./gradlew)
./gradlew assembleDebug    # APK em app/build/outputs/apk/debug/
```

### Interface mobile (`src/hud.rs`)

Mobile first: o app abre andando em primeira pessoa, com controles por toque.

| controle | onde | o que faz |
|---|---|---|
| arrastar o dedo | fora dos controles | vira a câmera (olhar) |
| joystick | canto esquerdo | anda/voa na direção da câmera (analógico: meia inclinação = meia velocidade) |
| `Voar`/`Andar` | direita, em cima | alterna entre voar (livre) e andar (colide com o chão) |
| `Pular`/`Subir` | direita, embaixo | andando pula; voando sobe (segurando) |
| `Abaixar`/`Descer` | direita, embaixo | andando abaixa a câmera e desacelera; voando desce |
| `Editor` | alto à direita | abre o editor na metade inferior |

Orientação: o **jogo roda travado em paisagem**; ao abrir o editor a tela **gira
para retrato** (metade de cima = mostrador, metade de baixo = painel) e volta
para paisagem ao fechar. A troca é feita em runtime por
`Activity.setRequestedOrientation` (JNI), e o `configChanges` do manifest trata a
rotação sem recriar a activity - o mundo, a planta e os sliders continuam.

No editor, o **mostrador fica na metade de cima** e o painel na de baixo:

- aba **Mundo**: sliders de todos os parâmetros do gerador (os mesmos do
  launcher, agrupados por seção), `Aplicar e gerar mundo` (regera em segundo
  plano com o novo tuning via `tuning::replace`) e `Voltar aos padrões`;
- aba **Natureza**: espécie e idade da planta; o preview 3D gira sozinho.

Os widgets são do **egui** (`egui` + `egui-winit`): o egui cuida de layout,
texto e sliders. O desenho é nosso (`src/egui_painter.rs` + `src/egui.wgsl`),
porque o `egui-wgpu` oficial ainda depende do wgpu 30 e o Enki usa o 31. No
modo jogo o egui só desenha: os toques são lidos do winit, já que o egui tem um
único ponteiro e o jogo precisa do joystick e do arrasto ao mesmo tempo.

A velocidade do movimento é ajustável no editor (slider `velocidade`, 0,5x a
20x, padrão 5x no celular): vale para andar e voar, e o joystick continua
analógico (meia inclinação = meia velocidade).

Pegadinha das fontes: no egui 0.38 as features padrão são vazias e as fontes
embutidas só entram com `default_fonts`. Sem ela todo caractere vira uma caixa
(.notdef) - por isso a dependência pede `features = ["bytemuck", "default_fonts"]`.

O `cargo ndk` compila **só a lib** (`--lib`): no Android não existe `main()`, e
o binário do desktop não é construído para o alvo. O workflow `build.yml` tem
o job `android`: em qualquer push ele gera o APK como artefato do Actions, e
em tags `v*` o APK vai junto dos jars na release, renomeado para
`enki-<versão>-debug.apk` (a versão sai do `Cargo.toml`).

Detalhe do GitHub Actions: em push de tag o workflow executado é o **do commit
da tag**, não o da `main`. Uma tag criada antes do job `android` existir nunca
gera APK, mesmo com a `main` já corrigida. O job `release` baixa os artefatos,
lista o que veio, falha se não houver `.jar` **e** `.apk` e usa
`fail_on_unmatched_files`, para uma release incompleta não passar em silêncio.

Estado atual: janela/surface, ciclo de vida da Activity, render do mundo,
HUD de toque e editor (mundo + natureza) entram pelo mesmo `App`. Ainda faltam
a conexão com o servidor Temenanki no celular, LOD de props e salvar o tuning.
O detalhe da arquitetura mobile está em [`docs-mobile.md`](docs-mobile.md).

## Launcher (`launcher/`, Java 17+)

Swing, sem dependências. Configura todas as opções acima, inicia o motor como
processo filho, mostra a saída, lista/apaga mundos do cache e exibe os mapas 2D.
A aba **Avançado** carrega `enki params` do próprio motor e deixa editar os 59
ajustes finos (tectônica, erosão, hidrologia, clima, relevo, mundo): os valores
diferentes do padrão são passados como `--set` e ficam salvos no
`launcher.properties`. Painéis divisíveis, console redimensionável, mapa em
janela separada e arrastar-e-soltar de `.bin`/`.ppm`/`.png` na janela.

A aba Mapa é também um gerenciador: mostra mundo, tipo, data e tamanho de cada
mapa (mesmo que o `.bin` do mundo já não exista), com filtro, total em disco e
ações para apagar os selecionados, apagar o mundo inteiro ou *limpar antigos*
mantendo só os N mundos mais novos.

```bash
cd launcher
javac -d out *.java
java -cp out Launcher
```

O campo "Executável" vem como `../target/release/enki` (o binário do
`cargo build --release`, relativo à pasta `launcher/`). O motor roda na "Pasta
de trabalho", por padrão `..` (a raiz do projeto, como no `cargo run`), então
`cache/` e `out/` ficam ao lado do `Cargo.toml`. A UI
fala com o motor pela interface `Engine`; uma futura `NativeEngine` (LWJGL via
JNI ou API de funções externas) entra no lugar do `ProcessEngine` sem mexer na
interface.

## Limitações conhecidas

- o mundo ainda é gerado inteiro em memória; a 200 km a célula fica grande. O
  render já usa chunks, a **geração** ainda não;
- `--mesh` não passa de `--size - 1` (cada vértice vem de uma célula);
- rios são faixas de cor no terreno, sem malha de água; bordas de lago ainda
  mostram o degrau da grade;
- a erosão hidráulica é single-thread;
- colisão só com o heightmap (sem rochas, árvores ou construções);
- LODs diferentes podem mostrar uma pequena mudança de sombreamento ao cruzar
  a fronteira;
- sem vegetação, rochas ou normais em alta frequência; calibração visual manual;
- no Android não há streaming (o mundo é gerado em memória, 256 células) nem
  LOD de props; a interface mobile é recente e calibração visual é manual.

## Créditos

- [levementesalgado](https://github.com/levementesalgado) — cálculos e visualizações de SIG no código
- [Gabicnt](https://github.com/Gabicnt) — direção artística e QA

O projeto segue [versionamento semântico](https://semver.org/lang/pt-BR/).

## v1.2.3 - correções da interface mobile

- **Fontes**: a dependência do egui agora pede `default_fonts`; sem ela não há
  fonte embutida e todo caractere virava `.notdef` (os retângulos no celular).
  Acentos incluídos.
- **Velocidade**: slider no editor (0,5x..20x, padrão 5x no celular) para
  andar e voar; o joystick continua analógico.
- **Orientação por modo**: o jogo roda travado em paisagem; o editor gira a
  tela para retrato (metade/metade) e volta ao fechar.
- **Botão Voar/Andar**: o toque agora alterna o modo de verdade (a flag era
  gravada mas não lida).
- `examples/egui_paint.rs`: desenha uma UI de exemplo num alvo offscreen para
  conferir o painter e a fonte sem aparelho.

## v1.2.2 - interface mobile (Android)

- **Mobile first**: HUD por toque no app Android - joystick analógico, arrastar
  para virar a câmera e botões `Voar`/`Andar`, `Pular`/`Subir`,
  `Abaixar`/`Descer`. No modo jogo os toques vêm do winit (vários dedos ao mesmo
  tempo); no editor vão para o egui.
- **Editor** na metade inferior da tela, com o mostrador na metade de cima:
  sliders de todo o tuning do mundo (aplica e regera em segundo plano) e o
  editor de natureza (espécie/idade com preview 3D da planta).
- **egui** como dependência da interface (`egui` + `egui-winit`); o desenho é
  próprio (`src/egui_painter.rs` + `src/egui.wgsl`) porque o `egui-wgpu` oficial
  ainda exige o wgpu 30 e o projeto usa o 31.
- `tuning::replace` troca os parâmetros em uso sem reiniciar (ponteiro atômico,
  valor anterior nunca liberado).
- `render_rect` (viewport) para o mostrador e `set_plant`/`render_plant` para o
  preview da planta reaproveitando o pipeline do terreno.
- Detalhes em [`docs-mobile.md`](docs-mobile.md).

## v1.2.1 - Android e folhagem instanciada

- **Android**: app nativo em `android/` reaproveitando o mesmo gerador e o
  mesmo render. O ponto de entrada é `enki::app::android_main` na `cdylib`,
  carregada por uma `NativeActivity` do winit; o Gradle compila com
  `cargo ndk` (arm64-v8a e x86_64) e empacota o APK. Mundo menor em memória no
  celular (256 células), sem cache em disco.
- **Folhagem instanciada**: cada variante de árvore guarda uma única malha de
  tufo + matrizes locais, e o shader escolhe (árvore, tufo) por
  `instance_index`. O modelo por variante cai de ~600 KB de folha para
  dezenas de KB, e o número de folhas por tufo pode crescer sem inflar a
  árvore. O OBJ do preview continua completo (`bake_tufts`).
- `src/main.rs` virou casca: todo o app está em `src/app.rs` (feature
  `render`), com `main()` no desktop e `android_main()` no Android.

## v1.1.1 - gerador de plantas no mundo

- Árvores **e arbustos** do mundo saem do gerador modular (`src/tree.rs`), não
  de OBJ: 4 variantes por árvore e 2 por arbusto, idade pela variante, um
  `PropModel` por variante e cada prop do mundo é só uma instância.
- Copa definida por volume (casca por espécie) e esqueleto por atração; a
  folhagem é distribuída em células espaciais, com tufos em casca.
- Tronco com perfil alométrico e fator de idade; copa acompanha a altura.
- Pinheiro com cone de base larga afunilando até o topo; arbusto cresce para
  os lados; salgueiro com tufos ao longo dos fios.
- Preview `enki plant` e a aba Natureza do launcher usam o mesmo gerador.
- `tools/render_tree.py` rasteriza o OBJ em 4 ângulos para revisão visual.

## Atualizações (geração de natureza, árvores e cliente)

**Props (vegetação e animais)**
- `src/terrain/scatter.rs` decide o que nasce onde: nada em mar, rio, lago ou
  fora da forma do mundo; inclinação máxima por espécie (o ângulo de repouso);
  distância real da água (mata ciliar, margem a <20 m).
- Espécies declaram tolerâncias (temperatura, umidade, altitude, inclinação),
  densidade e altura real. A escolha é uma roleta de aptidão — sem bioma
  rígido: o bioma é consequência das variáveis.
- Moitas por fBm com contraste (floresta fechada × clareira), Poisson disk com
  raio variável pela aptidão e espiral de Fibonacci para vários props por
  célula. Copas podem encostar; troncos não.
- Floresta em camadas: dossel (árvores ≥10 m) primeiro, sub-bosque e chão
  depois, usando a sombra das copas (sucessão em uma passada).
- Ajustes em runtime (aba Avançado do launcher): `scatter_stride`,
  `scatter_veg`, `scatter_animal`, `scatter_grove`, `scatter_size`.
- `species_biomes.csv` lista tolerâncias e afinidade de cada espécie pelos 9
  centros de Whittaker.

**Árvores modulares (`src/tree.rs`)**
- Base matemática calibrada: resposta de temperatura/água, estabelecimento,
  diâmetro e altura por idade, copa, base do tronco, bifurcação e conservação
  de área (da Vinci), com 21 arquétipos (bioma × estágio sucessional).
- `grow()` transforma clima + idade em malha (tronco, galhos por filotaxia,
  copa): idade define diâmetro, altura, nº de níveis, galhos e densidade.
- Volume primeiro: cada espécie define uma casca de copa (cone inclinado,
  cúpula larga, guarda-chuva, tufo baixo). O esqueleto cresce por atração
  (space colonization): pontos dentro da casca puxam os galhos até eles, então
  não sobra galho no lugar errado nem folha no vazio.
- A folhagem é distribuída em células espaciais (4 estratos × 9 setores × 3
  camadas de raio), não na ordem das pontas do esqueleto: cada célula recebe
  aglomerados, com Perlin para coerência e Collatz regulando o desvio. Cada
  aglomerado se ancora no nó mais próximo, então toda folha tem galho.
- Os tufos de folhagem (galhinho curto + folhas num elipsoide achatado) ficam
  menores no interior e maiores na camada externa, que fecha a silhueta.
  Palmeira e salgueiro mantêm frondes e fios compostos.
- O esqueleto nasce de vários pontos da parte alta do tronco (não tudo de um
  nó só), é preso dentro da casca (nada de galho saindo da copa) e as pontas
  que terminam longe de qualquer tufo são podadas - nenhum "arame" atravessa
  a copa. Galhos de ordem baixa saem grossos e o raio acompanha a idade.
- Tronco pelo perfil do levementesalgado: r(z) = (D/2)·(1 − 0,85·z/H)^0,75,
  com fator de idade (0,75 a 1,20) e sapopema na base - o tronco engorda de
  verdade entre 8 e 80 anos, não só no começo.
- O raio da copa acompanha a altura (fator 0,70 + 0,60·H/H_max), então árvores
  velhas continuam abrindo a copa depois que o diâmetro satura.
- Pinheiro: cone com base larga afunilando suavemente até o topo,
  f = (1−q)^0,65, e raio de copa 2× o da copa redonda equivalente.
- Um tufo por célula (o tufo já é 3D e antes eram 3 cards no mesmo ponto):
  mesmo volume com ~40% menos vértices e triângulos por árvore.
- `tools/render_tree.py` rasteriza o OBJ gerado (madeira/folha, 4 ângulos) para
  conferir silhueta sem abrir o launcher: `python3 tools/render_tree.py
  Olmo.obj saida.png` (requer numpy e Pillow).
- Cada tufo é uma casca: as folhas seguem direções de Fibonacci num elipsoide
  e apontam para fora, então não se cruzam nem entortam quando o tufo enche.
  O número de folhas por tufo cresce com o tamanho do tufo.
- Salgueiro: os fios caídos recebem tufos espaçados ao longo do comprimento
  (não folíolo a folíolo), com o tamanho do tufo ligado ao comprimento do fio.
- Arbusto cresce para os lados: copa mais larga que alta, caules abrindo entre
  35° e 72° da vertical, não só mais folhas.
- No render a folhagem é instanciada: cada variante guarda **uma** malha de
  tufo (40 folhas) + a matriz local de cada tufo num storage buffer, e o
  `instance_index` escolhe (árvore, tufo) no vertex shader. Os props de cada
  espécie continuam num buffer de instâncias (posição, rotação, escala, cor),
  então a árvore não carrega folha assada: o custo por variante cai de ~600 KB
  para dezenas de KB e o número de folhas por tufo pode crescer sem inflar o
  modelo.
- O caminho do OBJ (`enki plant`, launcher) continua assando os tufos na malha
  com `bake_tufts`, então o preview não muda.
- Pendências conhecidas: folíolo ainda é um losango plano (sem curvatura de
  folha); props não têm LOD, então muitas árvores visíveis custam caro no
  vertex shader (importante no celular).
- O OBJ do preview separa `usemtl wood` (tronco/galhos) de `usemtl leaf`
  (copa), para o launcher desenhar madeira e folhagem em paletas diferentes.
- No render, árvores usam 4 variantes procedurais por espécie (idade por
  variante) em vez do modelo fixo; o resto das espécies usa os OBJ.
- Silhuetas por espécie: pinheiro em cone com saia, bétula de copa alta,
  carvalho (tronco largo, raízes aparentes, copa esparsa), palmeira e salgueiro
  com folhas compostas (frondes e fios caídos), arbusto sem tronco (≤1 m).
  Modelos com neve ficam de fora por enquanto.
- `enki plant --species X --age N --out dir` grava a malha em OBJ e
  `enki species` lista as espécies; a aba Natureza do launcher mostra a planta
  girando (buffers reaproveitados entre quadros e ordenação por profundidade
  em baldes).

**Servidor e cliente**
- `temenanki-server` (repo Temenanki) transmite chunks + props por TCP;
  o cliente (`enki run --connect`) baixa a região ao redor do spawn/recentraliza
  ao andar. O visualizador do Enki é ferramenta de teste: o cliente do jogo é
  do Temenanki.
- Instanciação no render: um modelo por (espécie, variante) e matrizes por
  instância, então a densidade não custa geometria duplicada.
