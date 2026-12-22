# ADR 0003 — Directorio de split y detección de imágenes en macOS

Complemento de [ADR 0002](0002-input-linux.md) para `feature/macos`.

- Darwin no ofrece `/proc/<pid>/cwd`. El núcleo identifica al hijo directo por PID y hora de inicio (`PROC_PIDTBSDINFO`), comprueba su identidad antes y después de `PROC_PIDVNODEPATHINFO` y coteja dispositivo e inodo del directorio abierto con los del kernel. Si no puede verificarlo conserva el directorio de arranque. Ni OSC ni el texto de pantalla determinan la ruta.
- `/dev/fd/N` no es el enlace de Linux a un directorio. Evitamos resolver otra vez el nombre en `pre_exec`: el adaptador Unix vendorizado acepta en macOS un descriptor propio y ejecuta `fchdir` en el hijo antes de `exec`, propagando errores. No cambia el cwd de la interfaz ni se almacena el descriptor en el layout.
- El hilo del portapapeles consulta únicamente los tipos declarados por `NSPasteboard` mediante las dependencias Objective-C ya usadas por `arboard`. No decodifica imágenes, no crea archivos y no lee el portapapeles por iniciativa propia. El resto del pegado y el clic en la línea activa se comparten con Linux.
