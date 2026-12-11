import java.io.IOException;
import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.Path;

/**
 * Binário do motor embutido no jar (`native/<os>-<arch>/enki[.exe]`).
 *
 * O launcher extrai uma vez para o diretório temporário e roda como processo
 * filho: o mundo (que pode ter gigabytes) vive no processo do motor e volta
 * para o SO quando ele termina, em vez de ficar preso na memória da JVM.
 */
final class NativeBin {
    /** muda quando o formato de extração muda; força reextração */
    private static final String VERSION = "1";
    private static Path cached;
    private static boolean tried;

    private NativeBin() {
    }

    private static String osKey() {
        String os = System.getProperty("os.name", "").toLowerCase();
        if (os.contains("win")) return "windows";
        if (os.contains("mac")) return "macos";
        return "linux";
    }

    private static String archKey() {
        String a = System.getProperty("os.arch", "").toLowerCase();
        return a.contains("aarch64") || a.contains("arm64") ? "aarch64" : "x86_64";
    }

    private static boolean windows() {
        return osKey().equals("windows");
    }

    /**
     * Caminho do binário embutido já extraído, ou null se este jar não traz
     * binário para este sistema.
     */
    static synchronized Path embedded() {
        if (tried) return cached;
        tried = true;
        String exe = windows() ? "enki.exe" : "enki";
        String res = "/native/" + osKey() + "-" + archKey() + "/" + exe;
        try (InputStream in = NativeBin.class.getResourceAsStream(res)) {
            if (in == null) return null;
            byte[] bytes = in.readAllBytes();
            Path dir = Path.of(System.getProperty("java.io.tmpdir"), "enki-launcher-" + VERSION);
            Files.createDirectories(dir);
            Path bin = dir.resolve(exe);
            if (!Files.isRegularFile(bin) || Files.size(bin) != bytes.length) {
                Files.write(bin, bytes);
            }
            bin.toFile().setExecutable(true);
            cached = bin;
        } catch (IOException | RuntimeException e) {
            cached = null;
        }
        return cached;
    }
}
