import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.function.Consumer;

/** Roda o motor Rust como processo filho e repassa stdout+stderr linha a linha. */
final class ProcessEngine implements Engine {
    private volatile Process proc;

    /** a linha de comando que o motor entende (ver parse() no main.rs) */
    static List<String> command(String cmd, Settings s) {
        List<String> a = new ArrayList<>();
        a.add(s.exe());
        a.add(cmd);
        add(a, "--seed", String.valueOf(s.seed));
        add(a, "--size", String.valueOf(s.size));
        add(a, "--world", f(s.world));
        add(a, "--sea", f(s.sea));
        add(a, "--temp", f(s.temp));
        add(a, "--shape", s.shape);
        if (!"disco".equals(s.shape) && !"quadrado".equals(s.shape)) add(a, "--shape-aspect", f(s.aspect));
        if ("poligono".equals(s.shape)) {
            add(a, "--shape-sides", String.valueOf(s.sides));
            add(a, "--shape-round", f(s.round));
        }
        if (s.droplets > 0) add(a, "--droplets", String.valueOf(s.droplets));
        add(a, "--river", f(s.river));
        add(a, "--mesh", String.valueOf(s.mesh));
        add(a, "--speed", f(s.speed));
        add(a, "--w", String.valueOf(s.width));
        add(a, "--h", String.valueOf(s.height));
        add(a, "--cache", s.cacheDir);
        if (!s.worldFile.isBlank()) add(a, "--world-file", s.worldFile.trim());
        if (s.view > 0) add(a, "--view", f(s.view));
        if (s.walk) a.add("--walk");
        if (!s.cache) a.add("--no-cache");
        if (!s.erode) a.add("--no-erode");
        a.add(s.gpu ? "--gpu" : "--no-gpu");
        if (!"auto".equals(s.simd)) add(a, "--simd", s.simd);
        for (var e : s.tuning.entrySet()) add(a, "--set", e.getKey() + "=" + e.getValue());
        if (cmd.equals("map")) add(a, "--out", "out/");
        return a;
    }

    private static void add(List<String> a, String k, String v) {
        a.add(k);
        a.add(v);
    }

    /** ponto decimal sempre, mesmo com o sistema em pt-BR (o Rust não aceita vírgula) */
    private static String f(double v) {
        return String.format(Locale.ROOT, "%.2f", v);
    }

    @Override
    public synchronized void run(String cmd, Settings s, Consumer<String> log, Runnable onExit) throws IOException {
        if (isRunning()) throw new IllegalStateException("o motor já está em execução");
        List<String> c = command(cmd, s);
        log.accept("$ " + String.join(" ", c));
        Process p = new ProcessBuilder(c).directory(s.workDir().toFile()).redirectErrorStream(true).start();
        proc = p;
        Thread t = new Thread(() -> {
            try (BufferedReader r = new BufferedReader(new InputStreamReader(p.getInputStream(), StandardCharsets.UTF_8))) {
                String line;
                while ((line = r.readLine()) != null) log.accept(line);
            } catch (IOException ignored) {
                // processo encerrado
            }
            int code;
            try {
                code = p.waitFor();
            } catch (InterruptedException e) {
                code = -1;
            }
            log.accept("[processo terminou, código " + code + "]");
            onExit.run();
        }, "engine-output");
        t.setDaemon(true);
        t.start();
    }

    @Override
    public void stop() {
        Process p = proc;
        if (p != null) p.destroy();
    }

    @Override
    public boolean isRunning() {
        Process p = proc;
        return p != null && p.isAlive();
    }
}
