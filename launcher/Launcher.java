import javax.swing.*;
import javax.swing.border.EmptyBorder;
import javax.swing.event.DocumentEvent;
import javax.swing.event.DocumentListener;
import javax.swing.filechooser.FileNameExtensionFilter;
import javax.swing.text.BadLocationException;
import java.awt.*;
import java.awt.event.MouseAdapter;
import java.awt.event.MouseEvent;
import java.awt.event.WindowAdapter;
import java.awt.event.WindowEvent;
import java.awt.image.BufferedImage;
import java.io.BufferedInputStream;
import java.io.DataInputStream;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.text.ParseException;
import java.util.List;
import java.util.concurrent.ThreadLocalRandom;
import java.util.stream.Stream;

/**
 * Launcher do Enki OWG: configurações, iniciar/gerar o mundo, mundos em cache e
 * pré-visualização do mapa. Swing puro (sem dependências), Java 17+.
 *
 *   javac -d out *.java
 *   java -cp out Launcher
 */
public final class Launcher extends JFrame {
    private final Settings s = Settings.load();
    private final Engine engine = new ProcessEngine();

    // ---- campos ----
    private final JTextField binary = new JTextField(s.binary, 28);
    private final JTextField cwd = new JTextField(s.cwd, 28);
    private final JTextField worldFile = new JTextField(s.worldFile, 28);
    private final JButton rndSeed = new JButton("Aleatória");
    private final JSpinner seed = spin(s.seed, 0L, 4_294_967_295L, 1L, "0");
    private final JSpinner size = spin(s.size, 128, 8192, 100, "0");
    private final JSpinner world = spin(s.world, 1000.0, 400_000.0, 1000.0, "0");
    private final JSpinner droplets = spin(s.droplets, 0, 20_000_000, 10_000, "0");
    private final JSpinner river = spin(s.river, 0.2, 8.0, 0.1, "0.0");
    private final JSpinner mesh = spin(s.mesh, 64, 8192, 64, "0");
    private final JSpinner view = spin(s.view, 0.0, 400_000.0, 500.0, "0");
    private final JSpinner speed = spin(s.speed, 0.5, 400.0, 0.5, "0.0");
    private final JSpinner width = spin(s.width, 640, 7680, 80, "0");
    private final JSpinner height = spin(s.height, 360, 4320, 60, "0");
    private final JCheckBox walk = new JCheckBox("Começar andando no chão (F alterna voar/andar)", s.walk);
    private final JCheckBox cache = new JCheckBox("Usar cache do mundo em disco", s.cache);
    private final JCheckBox gpu = new JCheckBox("Tentar GPU no clima (conferido; cai no CPU se divergir)", s.gpu);
    private final JComboBox<String> simd = new JComboBox<>(new String[] {"auto", "avx2", "sse4.1", "neon", "scalar"});
    private final JTextField cacheDir = new JTextField(s.cacheDir, 14);

    // ---- ações / saída ----
    private final JButton play = new JButton("Jogar");
    private final JButton gen = new JButton("Só gerar mundo");
    private final JButton maps = new JButton("Gerar mapas 2D");
    private final JButton stop = new JButton("Parar");
    private final JTextArea log = new JTextArea(9, 60);

    // ---- abas ----
    private final DefaultListModel<Path> worlds = new DefaultListModel<>();
    private final JList<Path> worldList = new JList<>(worlds);
    private final MapView mapView = new MapView();
    private final JComboBox<String> mapKind = new JComboBox<>(new String[] {"relevo", "biomas", "agua"});

    private Launcher() {
        super("Enki OWG — launcher");
        simd.setSelectedItem(s.simd);
        setDefaultCloseOperation(EXIT_ON_CLOSE);
        addWindowListener(new WindowAdapter() {
            @Override
            public void windowClosing(WindowEvent e) {
                collect();
                s.save();
            }
        });

        JTabbedPane tabs = new JTabbedPane();
        tabs.addTab("Jogar", playTab());
        tabs.addTab("Mundos", worldsTab());
        tabs.addTab("Mapa", mapTab());

        log.setEditable(false);
        log.setFont(new Font(Font.MONOSPACED, Font.PLAIN, 12));
        JScrollPane logPane = new JScrollPane(log);
        logPane.setBorder(BorderFactory.createTitledBorder("Saída do motor"));

        setLayout(new BorderLayout());
        add(tabs, BorderLayout.CENTER);
        add(logPane, BorderLayout.SOUTH);
        setRunning(false);
        refreshWorlds();
        syncWorldFileMode();
        pack();
        setLocationRelativeTo(null);
    }

    // ================================================================ abas
    private JPanel playTab() {
        JPanel p = new JPanel(new GridBagLayout());
        p.setBorder(new EmptyBorder(10, 10, 10, 10));
        int y = 0;
        y = section(p, "Motor", y);
        y = row(p, "Executável", binaryRow(), y);
        y = row(p, "Pasta de trabalho (cache/, out/)", cwd, y);
        y = section(p, "Mundo", y);
        y = row(p, "Arquivo .bin (vazio = auto)", worldFileRow(), y);
        y = row(p, "Seed", seedRow(), y);
        y = row(p, "Grade (células por lado)", size, y);
        y = row(p, "Tamanho do mundo (m)", world, y);
        y = row(p, "Gotas de erosão (0 = auto)", droplets, y);
        y = row(p, "Densidade de rios (1 = padrão)", river, y);
        y = section(p, "Visualização", y);
        y = row(p, "Malha máxima (vértices)", mesh, y);
        y = row(p, "Distância de vista (m, 0 = auto)", view, y);
        y = row(p, "Janela (largura × altura)", sizeRow(), y);
        y = section(p, "Jogador", y);
        y = row(p, "Velocidade de caminhada (m/s)", speed, y);
        y = row(p, "", walk, y);
        y = section(p, "Desempenho (opcional)", y);
        y = row(p, "SIMD do gerador (auto = detecta)", simd, y);
        y = row(p, "", gpu, y);
        y = section(p, "Cache", y);
        y = row(p, "", cache, y);
        y = row(p, "Pasta do cache", cacheDir, y);

        play.addActionListener(e -> start("run"));
        gen.addActionListener(e -> start("gen"));
        maps.addActionListener(e -> start("map"));
        stop.addActionListener(e -> engine.stop());
        JPanel buttons = new JPanel(new FlowLayout(FlowLayout.RIGHT, 8, 0));
        buttons.add(stop);
        buttons.add(maps);
        buttons.add(gen);
        buttons.add(play);
        GridBagConstraints c = new GridBagConstraints();
        c.gridx = 0;
        c.gridy = y;
        c.gridwidth = 2;
        c.fill = GridBagConstraints.HORIZONTAL;
        c.insets = new Insets(14, 6, 0, 6);
        p.add(buttons, c);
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
                    setText(f.getFileName() + "   ·   " + mb + " MB   ·   " + Files.getLastModifiedTime(f).toString().replace('T', ' ').substring(0, 16));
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
        p.setPreferredSize(new Dimension(640, 220));
        return p;
    }

    private JPanel mapTab() {
        JButton load = new JButton("Recarregar");
        load.addActionListener(e -> reloadMap());
        mapKind.addActionListener(e -> reloadMap());
        JPanel bar = new JPanel(new FlowLayout(FlowLayout.LEFT, 8, 6));
        bar.add(new JLabel("Mapa:"));
        bar.add(mapKind);
        bar.add(load);
        bar.add(new JLabel("(gere com \"Gerar mapas 2D\" na aba Jogar)"));
        JPanel p = new JPanel(new BorderLayout());
        p.add(bar, BorderLayout.NORTH);
        p.add(mapView, BorderLayout.CENTER);
        p.setPreferredSize(new Dimension(640, 420));
        return p;
    }

    // ================================================================ ações
    private void start(String cmd) {
        collect();
        s.save();
        setRunning(true);
        try {
            engine.run(
                cmd,
                s,
                line -> SwingUtilities.invokeLater(() -> append(line)),
                () -> SwingUtilities.invokeLater(() -> {
                    setRunning(false);
                    refreshWorlds();
                    if (cmd.equals("map")) reloadMap();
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
        s.binary = binary.getText().trim().isEmpty() ? "../target/release/enki" : binary.getText().trim();
        s.cwd = cwd.getText().trim().isEmpty() ? ".." : cwd.getText().trim();
        s.worldFile = worldFile.getText().trim();
        s.seed = num(seed).longValue();
        s.size = num(size).intValue();
        s.world = num(world).doubleValue();
        s.droplets = num(droplets).intValue();
        s.river = num(river).doubleValue();
        s.mesh = num(mesh).intValue();
        s.view = num(view).doubleValue();
        s.speed = num(speed).doubleValue();
        s.width = num(width).intValue();
        s.height = num(height).intValue();
        s.walk = walk.isSelected();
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

    private void reloadMap() {
        collect();
        Path f = s.workDir().resolve("out").resolve("_" + mapKind.getSelectedItem() + ".ppm");
        try {
            mapView.setImage(readPpm(f));
        } catch (IOException e) {
            mapView.setImage(null);
            append("mapa indisponível (" + f.getFileName() + "): rode \"Gerar mapas 2D\" antes.");
        }
    }

    // ================================================================ widgets
    private JPanel binaryRow() {
        JButton pick = new JButton("…");
        pick.addActionListener(e -> {
            JFileChooser fc = new JFileChooser(s.workDir().toFile());
            if (fc.showOpenDialog(this) == JFileChooser.APPROVE_OPTION) binary.setText(fc.getSelectedFile().getPath());
        });
        JPanel p = new JPanel(new BorderLayout(4, 0));
        p.add(binary, BorderLayout.CENTER);
        p.add(pick, BorderLayout.EAST);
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
            + "Preenchido: carrega exatamente este arquivo, e seed/grade/tamanho/gotas são ignorados.");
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
        JPanel p = new JPanel(new BorderLayout(4, 0));
        p.add(worldFile, BorderLayout.CENTER);
        p.add(btns, BorderLayout.EAST);
        return p;
    }

    /** com um .bin escolhido, os parâmetros de geração não valem: desabilita os campos */
    private void syncWorldFileMode() {
        boolean manual = !worldFile.getText().isBlank();
        for (JSpinner sp : new JSpinner[] {seed, size, world, droplets}) {
            sp.setEnabled(!manual);
            ((JSpinner.DefaultEditor) sp.getEditor()).getTextField().setEnabled(!manual);
        }
        rndSeed.setEnabled(!manual);
        cache.setEnabled(!manual);
    }

    private void useSelectedWorld() {
        Path f = worldList.getSelectedValue();
        if (f == null) return;
        worldFile.setText(f.toAbsolutePath().toString());
        append("mundo escolhido: " + f.getFileName() + " (aba Jogar > Arquivo .bin)");
    }

    private JPanel sizeRow() {
        JPanel p = new JPanel(new FlowLayout(FlowLayout.LEFT, 6, 0));
        p.add(width);
        p.add(new JLabel("×"));
        p.add(height);
        return p;
    }

    private static int section(JPanel p, String title, int y) {
        JLabel l = new JLabel(title);
        l.setFont(l.getFont().deriveFont(Font.BOLD));
        GridBagConstraints c = new GridBagConstraints();
        c.gridx = 0;
        c.gridy = y;
        c.gridwidth = 2;
        c.anchor = GridBagConstraints.WEST;
        c.insets = new Insets(y == 0 ? 0 : 12, 6, 2, 6);
        p.add(l, c);
        return y + 1;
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
        c.fill = GridBagConstraints.HORIZONTAL;
        p.add(comp, c);
        return y + 1;
    }

    /** todos os números de um mesmo spinner têm que ter o mesmo tipo (Integer, Long ou Double) */
    @SuppressWarnings({"rawtypes", "unchecked"})
    private static JSpinner spin(Number v, Number min, Number max, Number step, String fmt) {
        JSpinner sp = new JSpinner(new SpinnerNumberModel(v, (Comparable) min, (Comparable) max, step));
        sp.setEditor(new JSpinner.NumberEditor(sp, fmt)); // sem separador de milhar
        ((JSpinner.DefaultEditor) sp.getEditor()).getTextField().setColumns(9);
        return sp;
    }

    private static Number num(JSpinner sp) {
        try {
            sp.commitEdit(); // pega o que foi digitado e não confirmado
        } catch (ParseException ignored) {
            // mantém o último valor válido
        }
        return (Number) sp.getValue();
    }

    // ================================================================ mapa
    private static final class MapView extends JPanel {
        private BufferedImage img;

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
        try {
            UIManager.setLookAndFeel(UIManager.getSystemLookAndFeelClassName());
        } catch (Exception ignored) {
            // fica no visual padrão
        }
        SwingUtilities.invokeLater(() -> new Launcher().setVisible(true));
    }
}
