import java.io.IOException;
import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;

/**
 * Binário do motor embutido no jar (`native/<os>-<arch>/enki[.exe]`).
 *
 * O launcher extrai para um cache fixo por SHA-256 do conteúdo
 * (`~/.cache/enki/bin/<sha256>/enki`) e roda como processo filho: o mundo (que
 * pode ter gigabytes) vive no processo do motor e volta para o SO quando ele
 * termina, em vez de ficar preso na memória da JVM.
 *
 * A extração é atômica (tmp + chmod + move atômico), então dois cliques em
 * "Gerar mundo" ao mesmo tempo não pisam no mesmo executável nem dão ETXTBSY.
 */
final class NativeBin {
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

    /** pasta de cache do executável: ~/.cache/enki (XDG_CACHE_HOME respeitado) */
    private static Path cacheRoot() {
        if (windows()) {
            String base = System.getenv("LOCALAPPDATA");
            if (base == null) base = System.getProperty("user.home");
            return Path.of(base, "Enki", "cache");
        }
        String xdg = System.getenv("XDG_CACHE_HOME");
        Path base = xdg != null && !xdg.isBlank()
            ? Path.of(xdg)
            : Path.of(System.getProperty("user.home"), ".cache");
        return base.resolve("enki");
    }

    private static String sha256(byte[] bytes) {
        try {
            byte[] d = MessageDigest.getInstance("SHA-256").digest(bytes);
            StringBuilder sb = new StringBuilder(d.length * 2);
            for (byte b : d) sb.append(String.format("%02x", b));
            return sb.toString();
        } catch (NoSuchAlgorithmException e) {
            throw new IllegalStateException("SHA-256 indisponível", e);
        }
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
            Path dir = cacheRoot().resolve("bin").resolve(sha256(bytes));
            Files.createDirectories(dir);
            Path bin = dir.resolve(exe);
            if (!Files.isRegularFile(bin)) {
                // tmp único por processo + move atômico: sem ETXTBSY nem corrida
                Path tmp = dir.resolve(exe + ".tmp-" + ProcessHandle.current().pid());
                Files.write(tmp, bytes);
                if (!tmp.toFile().setExecutable(true)) {
                    throw new IOException("não consegui marcar " + tmp + " como executável");
                }
                try {
                    Files.move(tmp, bin, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
                } catch (IOException e) {
                    // outro processo extraiu primeiro: o arquivo dele serve
                    Files.deleteIfExists(tmp);
                    if (!Files.isRegularFile(bin)) throw e;
                }
            }
            cached = bin;
        } catch (IOException | RuntimeException e) {
            cached = null;
        }
        return cached;
    }
}
