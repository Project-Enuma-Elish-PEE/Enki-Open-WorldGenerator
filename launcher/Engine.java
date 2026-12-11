import java.io.IOException;
import java.util.function.Consumer;

/**
 * Como o launcher conversa com o motor.
 * Hoje: processo filho ({@link ProcessEngine}).
 * Fase LWJGL: uma NativeEngine (JNI ou API de funções externas) com esta mesma
 * interface, e a UI do launcher não muda.
 */
interface Engine {
    /** comandos do motor: "run", "gen", "map", "shot". Não bloqueia; `log` e `onExit` vêm de outra thread. */
    void run(String command, Settings s, Consumer<String> log, Runnable onExit) throws IOException;

    void stop();

    boolean isRunning();
}
