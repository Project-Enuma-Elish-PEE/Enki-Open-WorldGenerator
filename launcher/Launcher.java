import javax.imageio.ImageIO;
import javax.swing.*;
import javax.swing.border.EmptyBorder;
import javax.swing.event.DocumentEvent;
import javax.swing.event.DocumentListener;
import javax.swing.filechooser.FileNameExtensionFilter;
import javax.swing.table.AbstractTableModel;
import javax.swing.table.DefaultTableModel;
import javax.swing.table.TableRowSorter;
import javax.swing.text.BadLocationException;
import java.awt.*;
import java.awt.datatransfer.DataFlavor;
import java.awt.event.MouseAdapter;
import java.awt.event.MouseEvent;
import java.awt.event.WindowAdapter;
import java.awt.event.WindowEvent;
import java.awt.image.BufferedImage;
import java.io.BufferedReader;
import java.io.BufferedInputStream;
import java.io.DataInputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.text.ParseException;
import java.text.SimpleDateFormat;
import java.util.ArrayList;
import java.util.Date;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.ThreadLocalRandom;
import java.util.concurrent.TimeUnit;
import java.util.regex.Pattern;
import java.util.stream.Stream;

/**
 * Launcher do Enki OWG: configurações, iniciar/gerar o mundo, mundos em cache e
 * pré-visualização do mapa. Swing puro (sem dependências), Java 17+.
 *
 *   javac -d out *.java
 *   java -cp out Launcher
 *
 * A interface é toda em painéis divisíveis (arraste as divisórias), o console
 * redimensiona junto, e dá para arrastar arquivos (.bin, .ppm, .png) para dentro
 * da janela ou abrir o mapa numa janela separada.
 */
public final class Launcher extends JFrame {
    private final Settings s = Settings.load();
    private final Engine engine = new ProcessEngine();

    // ---- campos de configuração ----
    private final JTextField binary = fitField(new JTextField(s.binary), 46);
    private final JTextField cwd = fitField(new JTextField(s.cwd), 46);
    private final JTextField worldFile = fitField(new JTextField(s.worldFile), 46);
    private final JButton rndSeed = new JButton("Aleatória");
    private final JSpinner seed = spin(s.seed, 0L, 4_294_967_295L, 1L, "0");
    private final JSpinner size = spin(s.size, 128, 8192, 100, "0");
    private final JSpinner world = spin(s.world, 1000.0, 400_000.0, 1000.0, "0");
    private final JSpinner sea = spin(s.sea, -500.0, 500.0, 10.0, "0");
    private final JSpinner temp = spin(s.temp, -30.0, 30.0, 1.0, "0.0");
    private final JComboBox<String> shape = new JComboBox<>(new String[] {"disco", "quadrado", "retangulo", "elipse", "poligono"});
    private final JSpinner aspect = spin(s.aspect, 0.2, 5.0, 0.1, "0.00");
    private final JSpinner sides = spin(s.sides, 3, 12, 1, "0");
    private final JSpinner round = spin(s.round, 0.0, 1.0, 0.05, "0.00");
    private final JSpinner droplets = spin(s.droplets, 0, 20_000_000, 10_000, "0");
    private final JSpinner river = spin(s.river, 0.2, 8.0, 0.1, "0.0");
    private final JSpinner mesh = spin(s.mesh, 64, 8192, 64, "0");
    private final JSpinner view = spin(s.view, 0.0, 400_000.0, 500.0, "0");
    private final JSpinner speed = spin(s.speed, 0.5, 400.0, 0.5, "0.0");
    private final JSpinner width = spin(s.width, 640, 7680, 80, "0");
    private final JSpinner height = spin(s.height, 360, 4320, 60, "0");
    private final JCheckBox walk = new JCheckBox("Começar andando no chão (F alterna voar/andar)", s.walk);
    private final JCheckBox erode = new JCheckBox("Erosão hidráulica + talude", s.erode);
    private final JCheckBox cache = new JCheckBox("Usar cache do mundo em disco", s.cache);
    private final JCheckBox gpu = new JCheckBox("Tentar GPU no clima (conferido; cai no CPU se divergir)", s.gpu);
    private final JComboBox<String> simd = new JComboBox<>(new String[] {"auto", "avx2", "sse4.1", "neon", "scalar"});
    private final JTextField cacheDir = fitField(new JTextField(s.cacheDir), 30);

    // ---- ações / saída ----
    private final JButton play = new JButton("Jogar");
    private final JButton gen = new JButton("Gerar mundo");
    private final JButton maps = new JButton("Gerar mapas 2D");
    private final JButton stop = new JButton("Parar");
    private final JTextArea log = new JTextArea(12, 80);
    private final JLabel status = new JLabel(" pronto");
    private final JProgressBar progressBar = new JProgressBar(0, 100);
    private int logFont = 12;

    // ---- mapa / mundos ----
    private final DefaultListModel<Path> worlds = new DefaultListModel<>();
    private final JList<Path> worldList = new JList<>(worlds);
    private final MapView mapView = new MapView();
    private final MapView mapWindowView = new MapView();
    private JFrame mapWindow;
    private BufferedImage currentMap;
    private final MapTableModel mapModel = new MapTableModel();
    private final JTable mapTable = new JTable(mapModel);
    private final TableRowSorter<MapTableModel> mapSorter = new TableRowSorter<>(mapModel);
    private final JTextField mapFilter = new JTextField();
    private boolean loadingMaps;
    private final JLabel mapSummary = new JLabel();

    // ---- aba avançada (gerada a partir de `enki params`) ----
    private final DefaultTableModel tuneModel =
        new DefaultTableModel(new Object[] {"Grupo", "Parâmetro", "Valor", "Padrão"}, 0) {
            @Override
            public boolean isCellEditable(int r, int c) {
                return c == 2;
            }
        };
    private final JTable tuneTable = new JTable(tuneModel);
    private final TableRowSorter<DefaultTableModel> tuneSorter = new TableRowSorter<>(tuneModel);
    private final JTextField tuneFilter = new JTextField();
    private boolean tuneLoaded;

    // ---- aba Natureza: preview 3D girando de uma planta ----
    private final JComboBox<String> plantSpecies = new JComboBox<>();
    private final JSlider plantAge = new JSlider(1, 130, 60);
    private final PlantView plantView = new PlantView();
    private final JLabel plantInfo = new JLabel(" ");
    private final Timer plantTimer = new Timer(40, e -> plantView.spin());

    private Launcher() {
        super("Enki Launcher");
        simd.setSelectedItem(s.simd);
        setDefaultCloseOperation(EXIT_ON_CLOSE);
        addWindowListener(new WindowAdapter() {
            @Override
            public void windowClosing(WindowEvent e) {
                collect();
                s.winW = getWidth();
                s.winH = getHeight();
                s.save();
            }
        });

        log.setEditable(false);
        log.setFont(new Font(Font.MONOSPACED, Font.PLAIN, logFont));

        JTabbedPane tabs = new JTabbedPane();
        tabs.addTab("Mapa", mapTab());
        tabs.addTab("Mundos", worldsTab());
        tabs.addTab("Natureza", natureTab());
        tabs.addTab("Avançado", advancedTab());
        tabs.addChangeListener(e -> {
            if ("Avançado".equals(tabs.getTitleAt(tabs.getSelectedIndex()))) loadTuning(false);
        });

        JSplitPane lower = new JSplitPane(JSplitPane.VERTICAL_SPLIT, tabs, consolePanel());
        lower.setResizeWeight(0.62);
        lower.setDividerLocation(430);
        JSplitPane main = new JSplitPane(JSplitPane.HORIZONTAL_SPLIT, settingsScroll(), lower);
        main.setResizeWeight(0.30);
        main.setDividerLocation(430);

        setLayout(new BorderLayout());
        add(toolbar(), BorderLayout.NORTH);
        add(main, BorderLayout.CENTER);
        add(statusBar(), BorderLayout.SOUTH);
        dropFiles(getRootPane());

        shape.setSelectedItem(s.shape);
        shape.addActionListener(e -> syncShapeMode());
        syncShapeMode();
        setRunning(false);
        refreshWorlds();
        refreshMapFiles(null);
        syncWorldFileMode();
        Dimension scr = Toolkit.getDefaultToolkit().getScreenSize();
        setSize(Math.max(900, Math.min(s.winW, scr.width)), Math.max(600, Math.min(s.winH, scr.height)));
        setLocationRelativeTo(null);
    }

    // ================================================================ barras
    private JToolBar toolbar() {
        play.addActionListener(e -> start("run"));
        gen.addActionListener(e -> start("gen"));
        maps.addActionListener(e -> start("map"));
        stop.addActionListener(e -> engine.stop());
        play.setToolTipText("Abrir a janela 3D do mundo");
        gen.setToolTipText("Só gerar o mundo e gravar no cache");
        maps.setToolTipText("Gerar os mapas 2D (relevo, biomas, água) em out/");
        stop.setToolTipText("Encerrar o processo do motor");

        JToolBar tb = new JToolBar();
        tb.setFloatable(false);
        tb.setBorder(new EmptyBorder(6, 8, 6, 8));
        tb.add(play);
        tb.addSeparator(new Dimension(8, 0));
        tb.add(gen);
        tb.add(maps);
        tb.addSeparator(new Dimension(8, 0));
        tb.add(stop);
        tb.add(Box.createHorizontalGlue());
        JButton save = new JButton("Salvar config");
        save.addActionListener(e -> {
            collect();
            s.save();
            append("configurações salvas em launcher.properties");
        });
        tb.add(save);
        return tb;
    }

    private JPanel statusBar() {
        progressBar.setStringPainted(true);
        progressBar.setPreferredSize(new Dimension(360, 20));
        progressBar.setString("");
        JPanel p = new JPanel(new BorderLayout(8, 0));
        p.setBorder(new EmptyBorder(2, 8, 2, 8));
        p.add(status, BorderLayout.WEST);
        p.add(progressBar, BorderLayout.EAST);
        return p;
    }

    /** linha "PROGRESS 0.42 erosao" do motor -> barra, sem poluir o console */
    private void showProgress(String line) {
        String[] f = line.trim().split("\\s+", 3);
        try {
            int pct = (int) Math.round(Double.parseDouble(f[1]) * 100);
            String stage = f.length > 2 ? f[2] : "";
            progressBar.setIndeterminate(false);
            progressBar.setValue(Math.max(0, Math.min(100, pct)));
            progressBar.setString(pct + "% " + stage);
        } catch (RuntimeException ignored) {
            // linha malformada: ignora
        }
    }

    private JPanel consolePanel() {
        JButton clear = new JButton("Limpar");
        clear.addActionListener(e -> log.setText(""));
        JButton bigger = new JButton("A+");
        JButton smaller = new JButton("A−");
        bigger.addActionListener(e -> setLogFont(logFont + 1));
        smaller.addActionListener(e -> setLogFont(logFont - 1));
        JPanel bar = new JPanel(new FlowLayout(FlowLayout.LEFT, 6, 2));
        bar.add(new JLabel("Saída do motor"));
        bar.add(Box.createHorizontalStrut(8));
        bar.add(smaller);
        bar.add(bigger);
        bar.add(clear);
        JPanel p = new JPanel(new BorderLayout());
        JScrollPane sc = new JScrollPane(log);
        p.add(bar, BorderLayout.NORTH);
        p.add(sc, BorderLayout.CENTER);
        return p;
    }

    private void setLogFont(int px) {
        logFont = Math.max(8, Math.min(28, px));
        log.setFont(new Font(Font.MONOSPACED, Font.PLAIN, logFont));
        log.repaint();
    }

    // ================================================================ painéis
    private JScrollPane settingsScroll() {
        JPanel p = new JPanel(new GridBagLayout());
        p.setBorder(new EmptyBorder(8, 8, 8, 8));
        int y = 0;
        y = section(p, "Mundo", y);
        y = row(p, "Arquivo .bin (vazio = auto)", worldFileRow(), y);
        y = row(p, "Seed", seedRow(), y);
        y = row(p, "Grade (células por lado)", size, y);
        y = row(p, "Tamanho do mundo (m)", world, y);
        y = row(p, "Nível do mar (m)", sea, y);
        y = section(p, "Forma do mundo", y);
        y = row(p, "Formato", shape, y);
        y = row(p, "Proporção (largura/altura)", aspect, y);
        y = row(p, "Lados do polígono", sides, y);
        y = row(p, "Arredondamento (0..1)", round, y);
        y = row(p, "Gotas de erosão (0 = auto)", droplets, y);
        y = row(p, "Densidade de rios (1 = padrão)", river, y);
        y = section(p, "Clima", y);
        y = row(p, "Temperatura (desvio °C)", temp, y);
        y = section(p, "Visualização", y);
        y = row(p, "Malha máxima (vértices)", mesh, y);
        y = row(p, "Distância de vista (m, 0 = auto)", view, y);
        y = row(p, "Janela (largura × altura)", sizeRow(), y);
        y = section(p, "Jogador", y);
        y = row(p, "Velocidade de caminhada (m/s)", speed, y);
        y = row(p, "", walk, y);
        y = section(p, "Desempenho", y);
        y = row(p, "SIMD do gerador (auto = detecta)", simd, y);
        y = row(p, "", gpu, y);
        y = row(p, "", erode, y);
        y = section(p, "Cache", y);
        y = row(p, "", cache, y);
        y = row(p, "Pasta do cache", cacheDir, y);
        y = section(p, "Motor", y);
        y = row(p, "Executável", binaryRow(), y);
        y = row(p, "Pasta de trabalho (cache/, out/)", cwd, y);

        GridBagConstraints c = new GridBagConstraints();
        c.gridx = 0;
        c.gridy = y;
        c.weighty = 1;
        p.add(Box.createVerticalGlue(), c);

        JScrollPane sc = new JScrollPane(p);
        sc.setBorder(BorderFactory.createTitledBorder("Configurações"));
        sc.getVerticalScrollBar().setUnitIncrement(18);
        return sc;
    }

    private JPanel mapTab() {
        JButton open = new JButton("Abrir…");
        open.addActionListener(e -> openMapFile());
        JButton reload = new JButton("Recarregar");
        reload.addActionListener(e -> refreshMapFiles(null));
        JButton detach = new JButton("Janela");
        detach.setToolTipText("Abrir o mapa numa janela separada (redimensionável)");
        detach.addActionListener(e -> toggleMapWindow());
        JButton delete = new JButton("Apagar");
        delete.setToolTipText("Apagar os mapas selecionados");
        delete.addActionListener(e -> deleteSelectedMaps());
        JButton deleteWorld = new JButton("Apagar mundo");
        deleteWorld.setToolTipText("Apagar a pasta inteira do mundo selecionado");
        deleteWorld.addActionListener(e -> deleteSelectedWorlds());
        JButton prune = new JButton("Limpar antigos…");
        prune.setToolTipText("Manter só os N mundos mais novos (não precisa do .bin)");
        prune.addActionListener(e -> pruneMaps());

        mapTable.setRowSorter(mapSorter);
        mapTable.setFillsViewportHeight(true);
        mapTable.setSelectionMode(ListSelectionModel.MULTIPLE_INTERVAL_SELECTION);
        mapTable.getSelectionModel().addListSelectionListener(e -> {
            if (!e.getValueIsAdjusting() && !loadingMaps) loadSelectedMap();
        });
        // mais novo primeiro
        mapSorter.setSortKeys(List.of(new RowSorter.SortKey(2, SortOrder.DESCENDING)));
        mapFilter.setToolTipText("Filtra por mundo ou tipo de mapa");
        mapFilter.getDocument().addDocumentListener(new DocumentListener() {
            private void apply() {
                String q = mapFilter.getText().trim();
                mapSorter.setRowFilter(q.isEmpty() ? null : RowFilter.regexFilter("(?i)" + Pattern.quote(q)));
            }

            @Override
            public void insertUpdate(DocumentEvent e) {
                apply();
            }

            @Override
            public void removeUpdate(DocumentEvent e) {
                apply();
            }

            @Override
            public void changedUpdate(DocumentEvent e) {
                apply();
            }
        });

        // duas linhas fixas: um FlowLayout único quebraria e o BorderLayout.NORTH
        // reservaria altura de uma linha só, cortando os botões extras
        JPanel bar1 = new JPanel(new FlowLayout(FlowLayout.LEFT, 6, 2));
        bar1.add(new JLabel("Filtrar:"));
        mapFilter.setColumns(8);
        bar1.add(mapFilter);
        bar1.add(open);
        bar1.add(reload);
        bar1.add(detach);
        JPanel bar2 = new JPanel(new FlowLayout(FlowLayout.LEFT, 6, 2));
        bar2.add(delete);
        bar2.add(deleteWorld);
        bar2.add(prune);
        JPanel bar = new JPanel();
        bar.setLayout(new BoxLayout(bar, BoxLayout.Y_AXIS));
        bar.add(bar1);
        bar.add(bar2);

        JPanel left = new JPanel(new BorderLayout(4, 4));
        left.add(bar, BorderLayout.NORTH);
        left.add(new JScrollPane(mapTable), BorderLayout.CENTER);

        JSplitPane sp = new JSplitPane(JSplitPane.HORIZONTAL_SPLIT, left, mapView);
        sp.setResizeWeight(0.45);
        sp.setDividerLocation(440);

        JPanel p = new JPanel(new BorderLayout());
        p.add(sp, BorderLayout.CENTER);
        JPanel foot = new JPanel(new BorderLayout());
        JLabel hint = new JLabel("  (arraste um .ppm/.png para cá; cada mundo grava os mapas na própria pasta)");
        hint.setForeground(Color.GRAY);
        mapSummary.setForeground(Color.GRAY);
        mapSummary.setBorder(new EmptyBorder(0, 6, 0, 6));
        foot.add(hint, BorderLayout.WEST);
        foot.add(mapSummary, BorderLayout.EAST);
        p.add(foot, BorderLayout.SOUTH);
        return p;
    }

    private JPanel worldsTab() {
        worldList.setCellRenderer(new DefaultListCellRenderer() {
            @Override
            public Component getListCellRendererComponent(JList<?> l, Object v, int i, boolean sel, boolean foc) {
                super.getListCellRendererComponent(l, v, i, sel, foc);
                Path f = (Path) v;
                try {
                    long mb = Files.size(f) / (1024 * 1024);
                    setText(f.getFileName() + "   ·   " + mb + " MB   ·   "
                        + Files.getLastModifiedTime(f).toString().replace('T', ' ').substring(0, 16));
                } catch (IOException e) {
                    setText(f.getFileName().toString());
                }
                return this;
            }
        });
        JButton refresh = new JButton("Atualizar");
        JButton use = new JButton("Usar selecionado");
        JButton delete = new JButton("Apagar selecionado");
        refresh.addActionListener(e -> refreshWorlds());
        use.addActionListener(e -> useSelectedWorld());
        delete.addActionListener(e -> deleteSelectedWorld());
        worldList.addMouseListener(new MouseAdapter() {
            @Override
            public void mouseClicked(MouseEvent e) {
                if (e.getClickCount() == 2) useSelectedWorld(); // duplo clique = usar
            }
        });
        JPanel bar = new JPanel(new FlowLayout(FlowLayout.LEFT, 8, 6));
        bar.add(refresh);
        bar.add(use);
        bar.add(delete);
        JPanel p = new JPanel(new BorderLayout());
        p.add(new JScrollPane(worldList), BorderLayout.CENTER);
        p.add(bar, BorderLayout.SOUTH);
        return p;
    }

    // ================================================================ natureza
    /** aba geral: substitui o menu principal e só mostra a planta girando */
    private JPanel natureTab() {
        if (plantSpecies.getItemCount() == 0) {
            for (String line : runCapture("species")) {
                String[] f = line.split("\\|");
                if (f.length >= 2 && !f[1].equals("Animal")) plantSpecies.addItem(f[0]);
            }
        }
        plantSpecies.addActionListener(e -> regenPlant());
        plantAge.addChangeListener(e -> {
            if (!plantAge.getValueIsAdjusting()) regenPlant();
        });
        JButton regen = new JButton("Gerar de novo");
        regen.addActionListener(e -> regenPlant());
        JPanel bar = new JPanel(new FlowLayout(FlowLayout.LEFT, 6, 4));
        bar.add(new JLabel("Espécie:"));
        bar.add(plantSpecies);
        bar.add(new JLabel("Idade:"));
        plantAge.setPreferredSize(new Dimension(160, 24));
        plantAge.setPaintTicks(true);
        plantAge.setMajorTickSpacing(30);
        bar.add(plantAge);
        bar.add(regen);
        bar.add(plantInfo);
        JPanel p = new JPanel(new BorderLayout());
        p.add(bar, BorderLayout.NORTH);
        p.add(plantView, BorderLayout.CENTER);
        plantTimer.start();
        SwingUtilities.invokeLater(this::regenPlant);
        return p;
    }

    /** gera o OBJ da planta escolhida com o motor e carrega no preview */
    private void regenPlant() {
        Object sp = plantSpecies.getSelectedItem();
        if (sp == null) return;
        Path out = Path.of(System.getProperty("java.io.tmpdir"), "enki-plant-preview");
        List<String> cmd = List.of(
            exePath(), "plant", "--species", sp.toString(),
            "--age", String.valueOf(plantAge.getValue()), "--out", out.toString()
        );
        try {
            Process p = new ProcessBuilder(cmd).directory(workDir().toFile()).redirectErrorStream(true).start();
            String path = null;
            try (BufferedReader r = new BufferedReader(new InputStreamReader(p.getInputStream(), StandardCharsets.UTF_8))) {
                String line;
                while ((line = r.readLine()) != null) {
                    if (line.endsWith(".obj")) path = line;
                }
            }
            p.waitFor();
            if (path == null) {
                plantInfo.setText("sem árvore para esse clima");
                return;
            }
            PlantMesh m = PlantMesh.read(Path.of(path));
            plantView.setMesh(m);
            plantInfo.setText(m.tris.size() + " triângulos · " + plantAge.getValue() + " anos");
        } catch (IOException | InterruptedException e) {
            plantInfo.setText("erro: " + e.getMessage());
        }
    }

    /** roda o motor e devolve as linhas da saída */
    private List<String> runCapture(String... args) {
        List<String> out = new ArrayList<>();
        List<String> cmd = new ArrayList<>();
        cmd.add(exePath());
        cmd.addAll(List.of(args));
        try {
            Process p = new ProcessBuilder(cmd).directory(workDir().toFile()).redirectErrorStream(true).start();
            try (BufferedReader r = new BufferedReader(new InputStreamReader(p.getInputStream(), StandardCharsets.UTF_8))) {
                String line;
                while ((line = r.readLine()) != null) out.add(line);
            }
            p.waitFor();
        } catch (IOException | InterruptedException e) {
            append("erro ao rodar o motor: " + e.getMessage());
        }
        return out;
    }

    private String exePath() {
        collect();
        return s.exe();
    }

    private Path workDir() {
        collect();
        return s.workDir();
    }

    /** malha lida do OBJ: triângulos em sequência (x,y,z por vértice) */
    private static final class PlantMesh {
        final List<float[]> tris = new ArrayList<>();
        /** caixa do modelo: raio no plano XZ e altura máxima (independe da rotação) */
        double maxR = 1e-3;
        double maxY = 1e-3;

        static PlantMesh read(Path f) throws IOException {
            PlantMesh m = new PlantMesh();
            List<float[]> vs = new ArrayList<>();
            List<int[]> fs = new ArrayList<>();
            List<Integer> mats = new ArrayList<>();
            int mat = 1; // 0 = madeira, 1 = folhagem
            for (String line : Files.readAllLines(f)) {
                if (line.startsWith("v ")) {
                    String[] t = line.trim().split("\\s+");
                    vs.add(new float[] {Float.parseFloat(t[1]), Float.parseFloat(t[2]), Float.parseFloat(t[3])});
                } else if (line.startsWith("usemtl")) {
                    mat = line.trim().split("\\s+")[1].equals("leaf") ? 1 : 0;
                } else if (line.startsWith("f ")) {
                    String[] t = line.trim().split("\\s+");
                    int[] idx = new int[t.length - 1];
                    for (int i = 1; i < t.length; i++) idx[i - 1] = Integer.parseInt(t[i].split("/")[0]) - 1;
                    fs.add(idx);
                    mats.add(mat);
                }
            }
            for (int fi = 0; fi < fs.size(); fi++) {
                int[] idx = fs.get(fi);
                float mt = mats.get(fi);
                for (int k = 1; k + 1 < idx.length; k++) {
                    float[] a = vs.get(idx[0]);
                    float[] b = vs.get(idx[k]);
                    float[] c = vs.get(idx[k + 1]);
                    m.tris.add(new float[] {a[0], a[1], a[2], b[0], b[1], b[2], c[0], c[1], c[2], mt});
                }
            }
            // caixa do modelo calculada uma vez (girar em Y não muda raio nem altura)
            for (float[] t : m.tris) {
                for (int k = 0; k < 3; k++) {
                    m.maxR = Math.max(m.maxR, Math.hypot(t[k * 3], t[k * 3 + 2]));
                    m.maxY = Math.max(m.maxY, t[k * 3 + 1]);
                }
            }
            return m;
        }
    }

    /** desenha a planta girando em torno de Y (buffers reutilizados, bucket sort) */
    private static final class PlantView extends JPanel {
        private static final int BUCKETS = 1024;
        /** paletas fixas de sombreamento (evitam um Color por triângulo por quadro) */
        private static final Color[] SHADES = new Color[64];
        private static final Color[] WOOD = new Color[64];
        static {
            for (int i = 0; i < SHADES.length; i++) {
                double k = i / (double) (SHADES.length - 1);
                int v = (int) (60 + 160 * k);
                SHADES[i] = new Color(v, Math.min(255, (int) (v * 1.1) + 20), (int) (v * 0.8));
                WOOD[i] = new Color((int) (80 + 100 * k), (int) (55 + 60 * k), (int) (35 + 30 * k));
            }
        }

        private PlantMesh mesh;
        private double ang;
        // buffers reutilizados entre quadros (realocados só quando a malha muda)
        private float[] proj; // x1,y1,x2,y2,x3,y3,profundidade por triângulo
        private int[] order;
        private int[] bucketHead;
        private int[] bucketNext;
        private int[] mat; // 0 = madeira, 1 = folhagem
        private final int[] px = new int[3];
        private final int[] py = new int[3];
        private long lastPaintNanos;
        private int tick;

        PlantView() {
            setBackground(new Color(28, 30, 34));
        }

        void setMesh(PlantMesh m) {
            mesh = m;
            int n = m.tris.size();
            proj = new float[n * 7];
            order = new int[n];
            bucketNext = new int[n];
            bucketHead = new int[BUCKETS];
            mat = new int[n];
            for (int i = 0; i < n; i++) mat[i] = (int) m.tris.get(i)[9];
            repaint();
        }

        void spin() {
            if (mesh == null) return;
            // aba escondida ou último quadro lento: não gasta repaint à toa
            if (!isShowing()) return;
            tick++;
            if (lastPaintNanos > 30_000_000L && (tick & 1) != 0) return;
            ang += 0.03;
            repaint();
        }

        @Override
        protected void paintComponent(Graphics g0) {
            super.paintComponent(g0);
            if (mesh == null || proj == null) return;
            long t0 = System.nanoTime();
            Graphics2D g = (Graphics2D) g0;
            g.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON);
            double ca = Math.cos(ang);
            double sa = Math.sin(ang);
            double scale = Math.min(getWidth() * 0.42 / mesh.maxR, getHeight() * 0.82 / mesh.maxY);
            double cx = getWidth() / 2.0;
            double cy = getHeight() * 0.94;
            int n = mesh.tris.size();
            if (n == 0) return;
            float dmin = Float.MAX_VALUE;
            float dmax = -Float.MAX_VALUE;
            for (int i = 0; i < n; i++) {
                float[] t = mesh.tris.get(i);
                float depth = 0;
                for (int k = 0; k < 3; k++) {
                    double x = t[k * 3];
                    double y = t[k * 3 + 1];
                    double z = t[k * 3 + 2];
                    double rx = x * ca - z * sa;
                    double rz = x * sa + z * ca;
                    proj[i * 7 + k * 2] = (float) (cx + rx * scale);
                    proj[i * 7 + k * 2 + 1] = (float) (cy - y * scale);
                    depth += (float) rz;
                }
                depth /= 3f;
                proj[i * 7 + 6] = depth;
                dmin = Math.min(dmin, depth);
                dmax = Math.max(dmax, depth);
            }
            // bucket sort por profundidade: O(n) e sem alocação por quadro
            java.util.Arrays.fill(bucketHead, -1);
            float span = Math.max(1e-3f, dmax - dmin);
            for (int i = 0; i < n; i++) {
                int b = (int) ((proj[i * 7 + 6] - dmin) / span * (BUCKETS - 1));
                b = Math.max(0, Math.min(BUCKETS - 1, b));
                bucketNext[i] = bucketHead[b];
                bucketHead[b] = i;
            }
            int oi = 0;
            for (int b = BUCKETS - 1; b >= 0; b--) { // longe primeiro (pintor)
                for (int i = bucketHead[b]; i >= 0; i = bucketNext[i]) order[oi++] = i;
            }
            for (int j = 0; j < n; j++) {
                int i = order[j];
                double k = 1.0 - (proj[i * 7 + 6] - dmin) / span; // perto = claro
                int si = (int) Math.max(0, Math.min(SHADES.length - 1, Math.round(k * (SHADES.length - 1))));
                g.setColor((mat[i] == 1 ? SHADES : WOOD)[si]);
                for (int v = 0; v < 3; v++) {
                    px[v] = (int) proj[i * 7 + v * 2];
                    py[v] = (int) proj[i * 7 + v * 2 + 1];
                }
                g.fillPolygon(px, py, 3);
            }
            lastPaintNanos = System.nanoTime() - t0;
        }
    }

    // ================================================================ avançado
    /** aba de ajustes finos: a lista vem do próprio motor (`enki params`) */
    private JPanel advancedTab() {
        tuneTable.setRowSorter(tuneSorter);
        tuneTable.setFillsViewportHeight(true);
        tuneTable.getColumnModel().getColumn(2).setPreferredWidth(140);
        tuneFilter.setToolTipText("Filtra por grupo ou nome");
        tuneFilter.getDocument().addDocumentListener(new DocumentListener() {
            private void apply() {
                String q = tuneFilter.getText().trim();
                tuneSorter.setRowFilter(q.isEmpty() ? null : RowFilter.regexFilter("(?i)" + Pattern.quote(q)));
            }

            @Override
            public void insertUpdate(DocumentEvent e) {
                apply();
            }

            @Override
            public void removeUpdate(DocumentEvent e) {
                apply();
            }

            @Override
            public void changedUpdate(DocumentEvent e) {
                apply();
            }
        });
        JButton reload = new JButton("Recarregar do motor");
        reload.addActionListener(e -> loadTuning(true));
        JButton reset = new JButton("Restaurar padrões");
        reset.addActionListener(e -> {
            for (int r = 0; r < tuneModel.getRowCount(); r++) {
                tuneModel.setValueAt(tuneModel.getValueAt(r, 3), r, 2);
            }
        });
        JPanel bar = new JPanel(new BorderLayout(6, 4));
        JPanel btns = new JPanel(new FlowLayout(FlowLayout.LEFT, 6, 2));
        btns.add(new JLabel("Filtrar:"));
        btns.add(tuneFilter);
        btns.add(reload);
        btns.add(reset);
        bar.add(btns, BorderLayout.WEST);
        tuneFilter.setColumns(18);

        JPanel p = new JPanel(new BorderLayout());
        p.add(bar, BorderLayout.NORTH);
        p.add(new JScrollPane(tuneTable), BorderLayout.CENTER);
        JLabel hint = new JLabel("  (valores vazios ou iguais ao padrão não são passados ao motor)");
        hint.setForeground(Color.GRAY);
        p.add(hint, BorderLayout.SOUTH);
        return p;
    }

    /** lê `enki params`: linhas grupo|chave|tipo|padrão */
    private void loadTuning(boolean force) {
        if (tuneLoaded && !force) return;
        collect();
        List<String[]> specs = new ArrayList<>();
        try {
            ProcessBuilder pb = new ProcessBuilder(s.exe(), "params");
            pb.directory(s.workDir().toFile());
            Process proc = pb.start();
            try (BufferedReader r = new BufferedReader(
                new InputStreamReader(proc.getInputStream(), StandardCharsets.UTF_8))) {
                String line;
                while ((line = r.readLine()) != null) {
                    String[] f = line.split("\\|", 4);
                    if (f.length == 4) specs.add(f);
                }
            }
            proc.waitFor(15, TimeUnit.SECONDS);
        } catch (IOException | RuntimeException e) {
            append("não consegui listar os parâmetros do motor: " + e.getMessage() + " (compile com cargo build --release)");
            return;
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            return;
        }
        if (specs.isEmpty()) {
            append("o motor não devolveu parâmetros; pressione \"Recarregar do motor\".");
            return;
        }
        tuneModel.setRowCount(0);
        for (String[] f : specs) {
            String key = f[1];
            String def = f[3];
            tuneModel.addRow(new Object[] {f[0], key, s.tuning.getOrDefault(key, def), def});
        }
        tuneLoaded = true;
    }

    /** tabela -> Settings.tuning: guarda só o que difere do padrão */
    private void collectTuning() {
        if (!tuneLoaded) return;
        for (int r = 0; r < tuneModel.getRowCount(); r++) {
            String key = String.valueOf(tuneModel.getValueAt(r, 1));
            String val = String.valueOf(tuneModel.getValueAt(r, 2)).trim();
            String def = String.valueOf(tuneModel.getValueAt(r, 3));
            if (val.isEmpty() || val.equals(def)) {
                s.tuning.remove(key);
            } else {
                s.tuning.put(key, val);
            }
        }
    }

    // ================================================================ ações
    private void start(String cmd) {
        collect();
        s.save();
        setRunning(true);
        progressBar.setIndeterminate(true);
        progressBar.setString("iniciando…");
        try {
            engine.run(
                cmd,
                s,
                line -> SwingUtilities.invokeLater(() -> {
                    if (line.startsWith("PROGRESS ")) {
                        showProgress(line);
                    } else {
                        append(line);
                    }
                }),
                () -> SwingUtilities.invokeLater(() -> {
                    setRunning(false);
                    progressBar.setIndeterminate(false);
                    progressBar.setValue(0);
                    progressBar.setString("");
                    refreshWorlds();
                    if (cmd.equals("map")) refreshMapFiles(null);
                }));
        } catch (IOException | RuntimeException e) {
            append("erro ao iniciar: " + e.getMessage());
            append("Confira o campo \"Executável\" (o binário do Enki compilado).");
            setRunning(false);
        }
    }

    private void setRunning(boolean r) {
        play.setEnabled(!r);
        gen.setEnabled(!r);
        maps.setEnabled(!r);
        stop.setEnabled(r);
        status.setText(r ? " rodando…" : " pronto");
    }

    private void append(String line) {
        log.append(line + "\n");
        if (log.getDocument().getLength() > 200_000) {
            try {
                log.getDocument().remove(0, 100_000);
            } catch (BadLocationException ignored) {
                // nada a fazer
            }
        }
        log.setCaretPosition(log.getDocument().getLength());
    }

    /** UI -> Settings */
    private void collect() {
        collectTuning();
        s.binary = binary.getText().trim().isEmpty() ? "../target/release/enki" : binary.getText().trim();
        s.cwd = cwd.getText().trim().isEmpty() ? ".." : cwd.getText().trim();
        s.worldFile = worldFile.getText().trim();
        s.seed = num(seed).longValue();
        s.size = num(size).intValue();
        s.world = num(world).doubleValue();
        s.sea = num(sea).doubleValue();
        s.temp = num(temp).doubleValue();
        Object sh = shape.getSelectedItem();
        s.shape = sh == null ? "disco" : sh.toString();
        s.aspect = num(aspect).doubleValue();
        s.sides = num(sides).intValue();
        s.round = num(round).doubleValue();
        s.droplets = num(droplets).intValue();
        s.river = num(river).doubleValue();
        s.mesh = num(mesh).intValue();
        s.view = num(view).doubleValue();
        s.speed = num(speed).doubleValue();
        s.width = num(width).intValue();
        s.height = num(height).intValue();
        s.walk = walk.isSelected();
        s.erode = erode.isSelected();
        s.cache = cache.isSelected();
        s.gpu = gpu.isSelected();
        Object sv = simd.getSelectedItem();
        s.simd = sv == null ? "auto" : sv.toString();
        s.cacheDir = cacheDir.getText().trim().isEmpty() ? "cache" : cacheDir.getText().trim();
    }

    private void refreshWorlds() {
        collect();
        worlds.clear();
        try (Stream<Path> st = Files.list(s.cachePath())) {
            st.filter(f -> f.getFileName().toString().startsWith("world_") && f.getFileName().toString().endsWith(".bin"))
                .sorted()
                .forEach(worlds::addElement);
        } catch (IOException ignored) {
            // pasta ainda não existe: nenhum mundo salvo
        }
    }

    private void deleteSelectedWorld() {
        List<Path> sel = worldList.getSelectedValuesList();
        if (sel.isEmpty()) return;
        int ok = JOptionPane.showConfirmDialog(
            this, "Apagar " + sel.size() + " mundo(s) do cache? Eles serão gerados de novo na próxima vez.", "Apagar", JOptionPane.OK_CANCEL_OPTION);
        if (ok != JOptionPane.OK_OPTION) return;
        for (Path f : sel) {
            try {
                Files.deleteIfExists(f);
            } catch (IOException e) {
                append("não consegui apagar " + f.getFileName() + ": " + e.getMessage());
            }
        }
        refreshWorlds();
    }

    private void useSelectedWorld() {
        Path f = worldList.getSelectedValue();
        if (f == null) return;
        worldFile.setText(f.toAbsolutePath().toString());
        append("mundo escolhido: " + f.getFileName() + " (painel de configurações > Arquivo .bin)");
    }

    // ================================================================ mapa
    /** varre out/ (subpastas por mundo + arquivos soltos) e remonta a lista */
    private void refreshMapFiles(Path keep) {
        collect();
        loadingMaps = true;
        mapModel.rows.clear();
        Path out = s.workDir().resolve("out");
        if (Files.isDirectory(out)) {
            try (Stream<Path> st = Files.walk(out)) {
                st.filter(Files::isRegularFile)
                    .filter(f -> {
                        String n = f.getFileName().toString().toLowerCase(Locale.ROOT);
                        return n.endsWith(".ppm") || n.endsWith(".png");
                    })
                    .sorted()
                    .forEach(f -> mapModel.rows.add(entryFor(f, out)));
            } catch (IOException ignored) {
                // sem out/: nenhum mapa
            }
        }
        mapModel.fireTableDataChanged();
        loadingMaps = false;
        updateMapSummary();
        if (keep != null) {
            selectMapPath(keep);
        } else if (mapModel.getRowCount() > 0) {
            mapTable.setRowSelectionInterval(0, 0);
        }
    }

    /** descreve um arquivo de mapa: pasta = mundo, nome = tipo, data e tamanho reais */
    private static MapEntry entryFor(Path f, Path root) {
        String name = f.getFileName().toString();
        String kind = name.contains(".") ? name.substring(0, name.lastIndexOf('.')) : name;
        while (kind.startsWith("_")) kind = kind.substring(1);
        Path parent = f.getParent();
        String world = parent != null && !parent.equals(root) ? parent.getFileName().toString() : "out";
        String date = "?";
        long size = 0;
        long millis = 0;
        try {
            millis = Files.getLastModifiedTime(f).toMillis();
            date = new SimpleDateFormat("yyyy-MM-dd HH:mm").format(new Date(millis));
            size = Files.size(f);
        } catch (IOException ignored) {
            // arquivo sumiu entre a varredura e a leitura
        }
        return new MapEntry(f.toAbsolutePath(), world, kind, date, size, millis);
    }

    private void loadSelectedMap() {
        int view = mapTable.getSelectedRow();
        if (view < 0) return;
        MapEntry e = mapModel.rows.get(mapTable.convertRowIndexToModel(view));
        loadMapFile(e.path);
    }

    private void loadMapFile(Path f) {
        try {
            showMap(readImage(f));
            status.setText(" mapa: " + f.getFileName() + " (" + f.getParent().getFileName() + ")");
        } catch (IOException e) {
            showMap(null);
            append("mapa indisponível (" + f.getFileName() + "): " + e.getMessage());
        }
    }

    private void showMap(BufferedImage img) {
        currentMap = img;
        mapView.setImage(img);
        mapWindowView.setImage(img);
    }

    private void openMapFile() {
        collect();
        Path start = Files.isDirectory(s.workDir().resolve("out")) ? s.workDir().resolve("out") : s.workDir();
        JFileChooser fc = new JFileChooser(start.toFile());
        fc.setFileFilter(new FileNameExtensionFilter("Mapas (.ppm, .png)", "ppm", "png"));
        if (fc.showOpenDialog(this) != JFileChooser.APPROVE_OPTION) return;
        selectMapPath(fc.getSelectedFile().toPath().toAbsolutePath());
    }

    /** seleciona o mapa na lista (adicionando se vier de fora) e mostra */
    private void selectMapPath(Path f) {
        f = f.toAbsolutePath();
        int idx = -1;
        for (int i = 0; i < mapModel.rows.size(); i++) {
            if (mapModel.rows.get(i).path.equals(f)) {
                idx = i;
                break;
            }
        }
        if (idx < 0) {
            Path out = s.workDir().resolve("out");
            mapModel.rows.add(entryFor(f, out));
            mapModel.fireTableDataChanged();
            idx = mapModel.rows.size() - 1;
        }
        int view = mapTable.convertRowIndexToView(idx);
        loadingMaps = true;
        mapTable.setRowSelectionInterval(view, view);
        mapTable.scrollRectToVisible(mapTable.getCellRect(view, 0, true));
        loadingMaps = false;
        loadMapFile(f);
    }

    /** resumo de espaço: mundos, mapas e total em disco */
    private void updateMapSummary() {
        java.util.Set<Path> dirs = new java.util.HashSet<>();
        long bytes = 0;
        for (MapEntry e : mapModel.rows) {
            dirs.add(e.path.getParent());
            bytes += e.size;
        }
        mapSummary.setText(String.format(
            "%d mundo(s) · %d mapa(s) · %.1f MB  ",
            dirs.size(), mapModel.rows.size(), bytes / (1024.0 * 1024.0)));
    }

    private List<MapEntry> selectedEntries() {
        List<MapEntry> out = new ArrayList<>();
        for (int view : mapTable.getSelectedRows()) {
            out.add(mapModel.rows.get(mapTable.convertRowIndexToModel(view)));
        }
        return out;
    }

    private boolean confirm(String msg) {
        return JOptionPane.showConfirmDialog(this, msg, "Confirmar", JOptionPane.OK_CANCEL_OPTION)
            == JOptionPane.OK_OPTION;
    }

    /** apaga só os arquivos selecionados (a pasta do mundo sai se ficar vazia) */
    private void deleteSelectedMaps() {
        List<MapEntry> sel = selectedEntries();
        if (sel.isEmpty()) return;
        if (!confirm("Apagar " + sel.size() + " mapa(s) selecionado(s)?")) return;
        for (MapEntry e : sel) {
            try {
                Files.deleteIfExists(e.path);
                removeEmptyParent(e.path);
            } catch (IOException ex) {
                append("não consegui apagar " + e.path.getFileName() + ": " + ex.getMessage());
            }
        }
        refreshMapFiles(null);
    }

    /** apaga a pasta inteira do(s) mundo(s) selecionado(s); arquivos soltos saem sozinhos */
    private void deleteSelectedWorlds() {
        List<MapEntry> sel = selectedEntries();
        if (sel.isEmpty()) return;
        Path out = s.workDir().resolve("out").toAbsolutePath().normalize();
        java.util.LinkedHashSet<Path> dirs = new java.util.LinkedHashSet<>();
        java.util.List<Path> loose = new ArrayList<>();
        for (MapEntry e : sel) {
            Path d = e.path.getParent();
            if (d != null && !d.equals(out) && d.startsWith(out)) dirs.add(d);
            else loose.add(e.path);
        }
        long bytes = 0;
        for (Path d : dirs) bytes += dirSize(d);
        if (!confirm("Apagar " + dirs.size() + " mundo(s) (" + (bytes / (1 << 20)) + " MB) e "
            + loose.size() + " arquivo(s) solto(s)?")) return;
        for (Path d : dirs) {
            try {
                deleteTree(d);
            } catch (IOException ex) {
                append("não consegui apagar " + d.getFileName() + ": " + ex.getMessage());
            }
        }
        for (Path f : loose) {
            try {
                Files.deleteIfExists(f);
            } catch (IOException ex) {
                append("não consegui apagar " + f.getFileName() + ": " + ex.getMessage());
            }
        }
        refreshMapFiles(null);
    }

    /** mantém os N mundos mais novos e apaga o resto (independe dos .bin) */
    private void pruneMaps() {
        java.util.LinkedHashMap<Path, List<MapEntry>> groups = new java.util.LinkedHashMap<>();
        for (MapEntry e : mapModel.rows) {
            groups.computeIfAbsent(e.path.getParent(), k -> new ArrayList<>()).add(e);
        }
        if (groups.isEmpty()) return;
        String v = JOptionPane.showInputDialog(
            this,
            "Manter os quantos mundos mais novos? (o resto dos mapas é apagado)",
            String.valueOf(Math.min(5, groups.size())));
        if (v == null) return;
        int keep;
        try {
            keep = Math.max(0, Integer.parseInt(v.trim()));
        } catch (NumberFormatException ex) {
            return;
        }
        List<Path> dirs = new ArrayList<>(groups.keySet());
        dirs.sort((a, b) -> Long.compare(newest(groups.get(b)), newest(groups.get(a))));
        if (keep >= dirs.size()) return;
        List<Path> doomed = dirs.subList(keep, dirs.size());
        Path out = s.workDir().resolve("out").toAbsolutePath().normalize();
        long bytes = 0;
        int files = 0;
        for (Path d : doomed) {
            files += groups.get(d).size();
            bytes += d.equals(out) ? groups.get(d).stream().mapToLong(e -> e.size).sum() : dirSize(d);
        }
        if (!confirm("Manter " + keep + " mundo(s) e apagar " + doomed.size() + " ("
            + files + " mapa(s), " + (bytes / (1 << 20)) + " MB)?")) return;
        for (Path d : doomed) {
            try {
                if (d.equals(out)) {
                    for (MapEntry e : groups.get(d)) Files.deleteIfExists(e.path);
                } else {
                    deleteTree(d);
                }
            } catch (IOException ex) {
                append("não consegui apagar " + d.getFileName() + ": " + ex.getMessage());
            }
        }
        refreshMapFiles(null);
    }

    private static long newest(List<MapEntry> es) {
        return es.stream().mapToLong(e -> e.millis).max().orElse(0);
    }

    private void removeEmptyParent(Path f) throws IOException {
        Path out = s.workDir().resolve("out").toAbsolutePath().normalize();
        Path parent = f.getParent();
        if (parent == null || parent.equals(out) || !parent.startsWith(out)) return;
        try (Stream<Path> st = Files.list(parent)) {
            if (st.findAny().isEmpty()) Files.delete(parent);
        }
    }

    private static long dirSize(Path d) {
        try (Stream<Path> st = Files.walk(d)) {
            return st.filter(Files::isRegularFile).mapToLong(f -> {
                try {
                    return Files.size(f);
                } catch (IOException e) {
                    return 0;
                }
            }).sum();
        } catch (IOException e) {
            return 0;
        }
    }

    private static void deleteTree(Path d) throws IOException {
        try (Stream<Path> st = Files.walk(d)) {
            for (Path p : st.sorted(java.util.Comparator.reverseOrder()).toList()) {
                Files.deleteIfExists(p);
            }
        }
    }

    /** janela separada, redimensionável, que acompanha o mapa atual */
    private void toggleMapWindow() {
        if (mapWindow != null) {
            mapWindow.dispose();
            mapWindow = null;
            return;
        }
        JFrame w = new JFrame("Enki Launcher — mapa");
        w.setDefaultCloseOperation(JFrame.DISPOSE_ON_CLOSE);
        w.add(new JScrollPane(mapWindowView));
        w.setSize(760, 760);
        w.setLocationRelativeTo(this);
        w.addWindowListener(new WindowAdapter() {
            @Override
            public void windowClosed(WindowEvent e) {
                mapWindow = null;
            }
        });
        mapWindowView.setImage(currentMap);
        w.setVisible(true);
        mapWindow = w;
    }

    /** arrastar e soltar arquivos na janela: .bin vira mundo escolhido, .ppm/.png vira mapa */
    private void dropFiles(JComponent target) {
        target.setTransferHandler(new TransferHandler() {
            @Override
            public boolean canImport(TransferSupport t) {
                return t.isDataFlavorSupported(DataFlavor.javaFileListFlavor);
            }

            @Override
            public boolean importData(TransferSupport t) {
                if (!canImport(t)) return false;
                try {
                    @SuppressWarnings("unchecked")
                    List<File> files = (List<File>) t.getTransferable().getTransferData(DataFlavor.javaFileListFlavor);
                    for (File f : files) {
                        String name = f.getName().toLowerCase(Locale.ROOT);
                        if (name.endsWith(".bin")) {
                            worldFile.setText(f.getAbsolutePath());
                            append("mundo arrastado: " + f.getName());
                        } else if (name.endsWith(".ppm") || name.endsWith(".png")) {
                            selectMapPath(f.toPath().toAbsolutePath());
                        } else {
                            append("formato não reconhecido: " + f.getName());
                        }
                    }
                    return true;
                } catch (Exception e) {
                    append("não consegui ler o arquivo arrastado: " + e.getMessage());
                    return false;
                }
            }
        });
    }

    // ================================================================ widgets
    private JPanel binaryRow() {
        JButton pick = new JButton("…");
        pick.addActionListener(e -> {
            JFileChooser fc = new JFileChooser(s.workDir().toFile());
            if (fc.showOpenDialog(this) == JFileChooser.APPROVE_OPTION) binary.setText(fc.getSelectedFile().getPath());
        });
        JPanel p = new JPanel(new FlowLayout(FlowLayout.LEFT, 4, 0));
        p.add(binary);
        p.add(pick);
        return p;
    }

    private JPanel seedRow() {
        rndSeed.addActionListener(e -> seed.setValue(ThreadLocalRandom.current().nextLong(0L, 4_294_967_296L)));
        JPanel p = new JPanel(new FlowLayout(FlowLayout.LEFT, 6, 0));
        p.add(seed);
        p.add(rndSeed);
        return p;
    }

    /** escolher o .bin do mundo à mão, em vez de deixar o motor achar pela equivalência de geração */
    private JPanel worldFileRow() {
        worldFile.setToolTipText("Vazio: o motor escolhe o .bin pela equivalência (seed, grade, gerador). "
            + "Preenchido: carrega exatamente este arquivo, e seed/grade/tamanho/mar/temperatura/gotas são ignorados.");
        worldFile.getDocument().addDocumentListener(new DocumentListener() {
            @Override
            public void insertUpdate(DocumentEvent e) {
                syncWorldFileMode();
            }

            @Override
            public void removeUpdate(DocumentEvent e) {
                syncWorldFileMode();
            }

            @Override
            public void changedUpdate(DocumentEvent e) {
                syncWorldFileMode();
            }
        });
        JButton pick = new JButton("…");
        pick.addActionListener(e -> {
            collect();
            Path start = Files.isDirectory(s.cachePath()) ? s.cachePath() : s.workDir();
            JFileChooser fc = new JFileChooser(start.toFile());
            fc.setFileFilter(new FileNameExtensionFilter("Mundo (.bin)", "bin"));
            if (fc.showOpenDialog(this) == JFileChooser.APPROVE_OPTION) {
                worldFile.setText(fc.getSelectedFile().getAbsolutePath());
            }
        });
        JButton auto = new JButton("Auto");
        auto.setToolTipText("Limpar: voltar a escolher o mundo pela equivalência de geração");
        auto.addActionListener(e -> worldFile.setText(""));
        JPanel btns = new JPanel(new FlowLayout(FlowLayout.LEFT, 4, 0));
        btns.add(pick);
        btns.add(auto);
        JPanel p = new JPanel(new FlowLayout(FlowLayout.LEFT, 4, 0));
        p.add(worldFile);
        p.add(btns);
        return p;
    }

    /** com um .bin escolhido, os parâmetros de geração não valem: desabilita os campos */
    private void syncWorldFileMode() {
        boolean manual = !worldFile.getText().isBlank();
        shape.setEnabled(!manual);
        for (JSpinner sp : new JSpinner[] {seed, size, world, sea, temp, droplets}) {
            sp.setEnabled(!manual);
            ((JSpinner.DefaultEditor) sp.getEditor()).getTextField().setEnabled(!manual);
        }
        rndSeed.setEnabled(!manual);
        cache.setEnabled(!manual);
        syncShapeMode();
    }

    /** só os campos que a forma escolhida usa ficam habilitados */
    private void syncShapeMode() {
        boolean manual = !worldFile.getText().isBlank();
        String sh = String.valueOf(shape.getSelectedItem());
        boolean poly = "poligono".equals(sh);
        boolean hasAspect = poly || "retangulo".equals(sh) || "elipse".equals(sh);
        for (Object[] e : new Object[][] {{aspect, hasAspect}, {sides, poly}, {round, poly}}) {
            JSpinner sp = (JSpinner) e[0];
            boolean on = (Boolean) e[1] && !manual;
            sp.setEnabled(on);
            ((JSpinner.DefaultEditor) sp.getEditor()).getTextField().setEnabled(on);
        }
    }

    private JPanel sizeRow() {
        JPanel p = new JPanel(new FlowLayout(FlowLayout.LEFT, 6, 0));
        p.add(width);
        p.add(new JLabel("×"));
        p.add(height);
        return p;
    }

    private static int section(JPanel p, String title, int y) {
        JLabel l = new JLabel(title.toUpperCase());
        l.setFont(l.getFont().deriveFont(Font.BOLD, 13f));
        l.setForeground(new Color(56, 84, 120));
        GridBagConstraints c = new GridBagConstraints();
        c.gridx = 0;
        c.gridy = y;
        c.gridwidth = 2;
        c.anchor = GridBagConstraints.WEST;
        c.fill = GridBagConstraints.HORIZONTAL;
        c.insets = new Insets(y == 0 ? 0 : 18, 6, 0, 6);
        p.add(l, c);
        c.gridy = y + 1;
        c.insets = new Insets(1, 6, 4, 6);
        p.add(new JSeparator(), c);
        return y + 2;
    }

    private static int row(JPanel p, String label, JComponent comp, int y) {
        GridBagConstraints c = new GridBagConstraints();
        c.gridy = y;
        c.insets = new Insets(2, 6, 2, 6);
        c.anchor = GridBagConstraints.WEST;
        c.gridx = 0;
        p.add(new JLabel(label), c);
        c.gridx = 1;
        c.weightx = 1;
        // controles com tamanho próprio ficam no tamanho do conteúdo; só os
        // que realmente pedem a linha inteira (painéis etc.) são esticados
        boolean own = comp instanceof JSpinner || comp instanceof JComboBox || comp instanceof JTextField;
        c.fill = own ? GridBagConstraints.NONE : GridBagConstraints.HORIZONTAL;
        p.add(comp, c);
        return y + 1;
    }

    /** todos os números de um mesmo spinner têm que ter o mesmo tipo (Integer, Long ou Double) */
    @SuppressWarnings({"rawtypes", "unchecked"})
    private static JSpinner spin(Number v, Number min, Number max, Number step, String fmt) {
        JSpinner sp = new JSpinner(new SpinnerNumberModel(v, (Comparable) min, (Comparable) max, step));
        sp.setEditor(new JSpinner.NumberEditor(sp, fmt)); // sem separador de milhar
        fitSpinner(sp);
        sp.addChangeListener(e -> fitSpinner(sp));
        return sp;
    }

    /** campo de texto do tamanho do conteúdo (até `max`), reajustado ao digitar */
    private static JTextField fitField(JTextField f, int max) {
        Runnable fit = () -> f.setColumns(Math.min(max, Math.max(6, f.getText().length() + 3)));
        fit.run();
        f.getDocument().addDocumentListener(new DocumentListener() {
            @Override
            public void insertUpdate(DocumentEvent e) {
                fit.run();
            }

            @Override
            public void removeUpdate(DocumentEvent e) {
                fit.run();
            }

            @Override
            public void changedUpdate(DocumentEvent e) {
                fit.run();
            }
        });
        return f;
    }

    /** caixa do spinner do tamanho do valor atual + uma folga */
    private static void fitSpinner(JSpinner sp) {
        JSpinner.DefaultEditor ed = (JSpinner.DefaultEditor) sp.getEditor();
        javax.swing.JFormattedTextField f = ed.getTextField();
        f.setColumns(Math.max(4, f.getText().length() + 3));
        sp.revalidate();
    }

    private static Number num(JSpinner sp) {
        try {
            sp.commitEdit(); // pega o que foi digitado e não confirmado
        } catch (ParseException ignored) {
            // mantém o último valor válido
        }
        return (Number) sp.getValue();
    }

    // ================================================================ imagem
    private static final class MapView extends JPanel {
        private BufferedImage img;

        MapView() {
            setBackground(new Color(32, 32, 36));
        }

        void setImage(BufferedImage i) {
            img = i;
            repaint();
        }

        @Override
        protected void paintComponent(Graphics g0) {
            super.paintComponent(g0);
            if (img == null) return;
            Graphics2D g = (Graphics2D) g0;
            g.setRenderingHint(RenderingHints.KEY_INTERPOLATION, RenderingHints.VALUE_INTERPOLATION_BILINEAR);
            double k = Math.min(getWidth() / (double) img.getWidth(), getHeight() / (double) img.getHeight());
            int w = (int) (img.getWidth() * k);
            int h = (int) (img.getHeight() * k);
            g.drawImage(img, (getWidth() - w) / 2, (getHeight() - h) / 2, w, h, null);
        }
    }

    private static BufferedImage readImage(Path f) throws IOException {
        String name = f.getFileName().toString().toLowerCase(Locale.ROOT);
        if (name.endsWith(".ppm")) return readPpm(f);
        BufferedImage img = ImageIO.read(f.toFile());
        if (img == null) throw new IOException("formato de imagem não reconhecido");
        return img;
    }

    /** uma linha da lista de mapas */
    private static final class MapEntry {
        final Path path;
        final String world;
        final String kind;
        final String date;
        final long size;
        /** data em milissegundos (ordenação e limpeza, independente do texto) */
        final long millis;

        MapEntry(Path path, String world, String kind, String date, long size, long millis) {
            this.path = path;
            this.world = world;
            this.kind = kind;
            this.date = date;
            this.size = size;
            this.millis = millis;
        }
    }

    /** tabela somente-leitura: mundo, tipo, data e tamanho */
    private static final class MapTableModel extends AbstractTableModel {
        private static final String[] COLS = {"Mundo", "Mapa", "Data", "MB"};
        final List<MapEntry> rows = new ArrayList<>();

        @Override
        public int getRowCount() {
            return rows.size();
        }

        @Override
        public int getColumnCount() {
            return COLS.length;
        }

        @Override
        public String getColumnName(int c) {
            return COLS[c];
        }

        @Override
        public Object getValueAt(int r, int c) {
            MapEntry e = rows.get(r);
            return switch (c) {
                case 0 -> e.world;
                case 1 -> e.kind;
                case 2 -> e.date;
                default -> e.size / (1024 * 1024);
            };
        }
    }

    /** lê PPM binário (P6), o formato que o motor grava nos mapas */
    private static BufferedImage readPpm(Path f) throws IOException {
        try (DataInputStream in = new DataInputStream(new BufferedInputStream(Files.newInputStream(f)))) {
            if (!"P6".equals(token(in))) throw new IOException("não é P6");
            int w = Integer.parseInt(token(in));
            int h = Integer.parseInt(token(in));
            token(in); // valor máximo (255)
            byte[] raw = in.readNBytes(w * h * 3);
            if (raw.length < w * h * 3) throw new IOException("arquivo truncado");
            int[] px = new int[w * h];
            for (int i = 0; i < px.length; i++) {
                px[i] = ((raw[i * 3] & 255) << 16) | ((raw[i * 3 + 1] & 255) << 8) | (raw[i * 3 + 2] & 255);
            }
            BufferedImage img = new BufferedImage(w, h, BufferedImage.TYPE_INT_RGB);
            img.setRGB(0, 0, w, h, px, 0, w);
            return img;
        } catch (NumberFormatException e) {
            throw new IOException("cabeçalho PPM inválido", e);
        }
    }

    private static String token(DataInputStream in) throws IOException {
        int c;
        do {
            c = in.read();
        } while (c != -1 && Character.isWhitespace(c));
        StringBuilder sb = new StringBuilder();
        while (c != -1 && !Character.isWhitespace(c)) {
            sb.append((char) c);
            c = in.read();
        }
        return sb.toString();
    }

    public static void main(String[] args) {
        // diagnóstico: mostra onde ficam o executável e os dados
        if (args.length > 0 && args[0].equals("--where")) {
            Settings st = Settings.load();
            System.out.println("trabalho: " + st.workDir());
            System.out.println("mundos:   " + st.cachePath());
            System.out.println("mapas:    " + st.workDir().resolve("out"));
            return;
        }
        // diagnóstico: só extrai o binário embutido e imprime o caminho
        if (args.length > 0 && args[0].equals("--extract-bin")) {
            Path p = NativeBin.embedded();
            System.out.println(p == null ? "(sem binário embutido para este sistema)" : p);
            return;
        }
        try {
            UIManager.setLookAndFeel(UIManager.getSystemLookAndFeelClassName());
        } catch (Exception ignored) {
            // fica no visual padrão
        }
        SwingUtilities.invokeLater(() -> new Launcher().setVisible(true));
    }
}
