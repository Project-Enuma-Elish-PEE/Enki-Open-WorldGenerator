import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Properties;

/** Configurações do launcher, guardadas em launcher.properties (na pasta onde o launcher roda). */
final class Settings {
    static final Path FILE = Path.of("launcher.properties");

    /** caminho do executável do motor, relativo à pasta do launcher (nome simples = procura no PATH) */
    String binary = "../target/release/enki";
    /** pasta onde o motor roda: cache/ e out/ ficam aqui (como no `cargo run`, a raiz do projeto) */
    String cwd = "..";
    /** .bin escolhido à mão; vazio = o motor escolhe pela equivalência (seed, grade, gerador) */
    String worldFile = "";
    long seed = 7;
    int size = 1500;
    double world = 28_960;
    /** nível do mar em metros */
    double sea = 0;
    /** desvio de temperatura em °C */
    double temp = 0;
    /** forma do mundo: disco, quadrado, retangulo, elipse ou poligono */
    String shape = "disco";
    /** proporção largura/altura (retângulo, elipse, polígono) */
    double aspect = 1.0;
    /** lados do polígono (3..12) */
    int sides = 6;
    /** arredondamento do polígono (0 = cantos vivos, 1 = círculo) */
    double round = 0.0;
    /** gotas de erosão; 0 = automático (0,125 por célula da grade) */
    int droplets = 0;
    /** multiplicador de densidade de rios: 1 = padrão, >1 = mais rios e afluentes */
    double river = 1;
    int mesh = 1024;
    /** distância de desenho em metros; 0 = automático */
    double view = 0;
    /** velocidade de caminhada em m/s */
    double speed = 8;
    int width = 1600;
    int height = 900;
    boolean walk = false;
    boolean erode = true;
    boolean cache = true;
    /** tenta o compute da GPU no clima (conferido; cai no CPU se divergir) */
    boolean gpu = true;
    /** backend SIMD: "auto" detecta em tempo de execução */
    String simd = "auto";
    /** ajustes finos do gerador sobrescritos (chave -> valor); o resto usa o padrão do motor */
    final Map<String, String> tuning = new LinkedHashMap<>();
    String cacheDir = "cache";
    /** tamanho da janela do launcher, lembrado entre execuções */
    int winW = 1220;
    int winH = 820;

    static Settings load() {
        Settings s = new Settings();
        Properties p = new Properties();
        try (InputStream in = Files.newInputStream(FILE)) {
            p.load(in);
        } catch (IOException e) {
            return s; // primeira execução: padrões
        }
        s.binary = p.getProperty("binary", s.binary);
        s.cwd = p.getProperty("cwd", s.cwd);
        s.worldFile = p.getProperty("worldFile", s.worldFile);
        s.seed = num(p, "seed", s.seed);
        s.size = (int) num(p, "size", s.size);
        s.world = dbl(p, "world", s.world);
        s.sea = dbl(p, "sea", s.sea);
        s.temp = dbl(p, "temp", s.temp);
        s.shape = p.getProperty("shape", s.shape);
        s.aspect = dbl(p, "aspect", s.aspect);
        s.sides = (int) num(p, "sides", s.sides);
        s.round = dbl(p, "round", s.round);
        s.droplets = (int) num(p, "droplets", s.droplets);
        s.river = dbl(p, "river", s.river);
        s.mesh = (int) num(p, "mesh", s.mesh);
        s.view = dbl(p, "view", s.view);
        s.speed = dbl(p, "speed", s.speed);
        s.width = (int) num(p, "width", s.width);
        s.height = (int) num(p, "height", s.height);
        s.walk = Boolean.parseBoolean(p.getProperty("walk", String.valueOf(s.walk)));
        s.erode = Boolean.parseBoolean(p.getProperty("erode", String.valueOf(s.erode)));
        s.cache = Boolean.parseBoolean(p.getProperty("cache", String.valueOf(s.cache)));
        s.gpu = Boolean.parseBoolean(p.getProperty("gpu", String.valueOf(s.gpu)));
        s.simd = p.getProperty("simd", s.simd);
        s.cacheDir = p.getProperty("cacheDir", s.cacheDir);
        s.winW = (int) num(p, "winW", s.winW);
        s.winH = (int) num(p, "winH", s.winH);
        for (String k : p.stringPropertyNames()) {
            if (k.startsWith("tune.")) s.tuning.put(k.substring(5), p.getProperty(k));
        }
        return s;
    }

    void save() {
        Properties p = new Properties();
        p.setProperty("binary", binary);
        p.setProperty("cwd", cwd);
        p.setProperty("worldFile", worldFile);
        p.setProperty("seed", String.valueOf(seed));
        p.setProperty("size", String.valueOf(size));
        p.setProperty("world", String.valueOf(world));
        p.setProperty("sea", String.valueOf(sea));
        p.setProperty("temp", String.valueOf(temp));
        p.setProperty("shape", shape);
        p.setProperty("aspect", String.valueOf(aspect));
        p.setProperty("sides", String.valueOf(sides));
        p.setProperty("round", String.valueOf(round));
        p.setProperty("droplets", String.valueOf(droplets));
        p.setProperty("river", String.valueOf(river));
        p.setProperty("mesh", String.valueOf(mesh));
        p.setProperty("view", String.valueOf(view));
        p.setProperty("speed", String.valueOf(speed));
        p.setProperty("width", String.valueOf(width));
        p.setProperty("height", String.valueOf(height));
        p.setProperty("walk", String.valueOf(walk));
        p.setProperty("erode", String.valueOf(erode));
        p.setProperty("cache", String.valueOf(cache));
        p.setProperty("gpu", String.valueOf(gpu));
        p.setProperty("simd", simd);
        p.setProperty("cacheDir", cacheDir);
        p.setProperty("winW", String.valueOf(winW));
        p.setProperty("winH", String.valueOf(winH));
        for (Map.Entry<String, String> e : tuning.entrySet()) {
            p.setProperty("tune." + e.getKey(), e.getValue());
        }
        try (OutputStream out = Files.newOutputStream(FILE)) {
            p.store(out, "Enki OWG launcher");
        } catch (IOException ignored) {
            // sem permissão de escrita: segue com as configurações em memória
        }
    }

    /** pasta de dados do usuário (usada quando o cwd não serve) */
    static Path dataDir() {
        String os = System.getProperty("os.name", "").toLowerCase();
        String home = System.getProperty("user.home");
        if (os.contains("win")) {
            String app = System.getenv("APPDATA");
            return Path.of(app != null ? app : home, "Enki");
        }
        if (os.contains("mac")) return Path.of(home, "Library", "Application Support", "Enki");
        String xdg = System.getenv("XDG_DATA_HOME");
        return (xdg != null && !xdg.isBlank() ? Path.of(xdg) : Path.of(home, ".local", "share")).resolve("enki");
    }

    /**
     * pasta de trabalho do motor (cache/ e out/ ficam aqui). Um cwd relativo é
     * resolvido a partir de onde o launcher foi iniciado; se cair em $HOME, na
     * raiz ou num lugar sem escrita (duplo clique no .jar), usa a pasta de
     * dados do usuário - mundo e mapas nunca somem nem vão parar em lugar errado.
     */
    Path workDir() {
        Path p = Path.of(cwd);
        if (!p.isAbsolute()) p = Path.of(System.getProperty("user.dir")).resolve(p);
        p = p.normalize();
        Path home = Path.of(System.getProperty("user.home")).toAbsolutePath().normalize();
        boolean bad = p.equals(home) || p.equals(home.getParent()) || p.getParent() == null;
        if (!bad) {
            try {
                Files.createDirectories(p);
                bad = !Files.isWritable(p);
            } catch (IOException e) {
                bad = true;
            }
        }
        if (bad) {
            p = dataDir();
            try {
                Files.createDirectories(p);
            } catch (IOException ignored) {
                // segue com o caminho; o erro real aparece ao rodar o motor
            }
        }
        return p;
    }

    /** o que passar ao ProcessBuilder: caminho absoluto se houver pasta, senão o nome (PATH) */
    String exe() {
        Path b = Path.of(binary);
        if (b.getParent() != null) {
            if (Files.isRegularFile(b)) return b.toAbsolutePath().toString();
            Path emb = NativeBin.embedded();
            return emb != null ? emb.toString() : b.toAbsolutePath().toString();
        }
        // nome simples: procura onde o cargo coloca o binário antes de cair no PATH
        for (String dir : new String[] {"target/release", "target/debug", "."}) {
            for (String ext : new String[] {"", ".exe"}) {
                Path c = workDir().resolve(dir).resolve(binary + ext);
                if (Files.isRegularFile(c)) return c.toString();
            }
        }
        // não achou no projeto: usa o binário embutido no jar (se houver)
        Path emb = NativeBin.embedded();
        return emb != null ? emb.toString() : binary;
    }

    Path cachePath() {
        Path c = Path.of(cacheDir);
        return c.isAbsolute() ? c : workDir().resolve(c);
    }

    private static long num(Properties p, String k, long d) {
        try {
            return Long.parseLong(p.getProperty(k));
        } catch (RuntimeException e) {
            return d;
        }
    }

    private static double dbl(Properties p, String k, double d) {
        try {
            return Double.parseDouble(p.getProperty(k));
        } catch (RuntimeException e) {
            return d;
        }
    }
}
