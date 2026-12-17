# FICSIT CAD · Planificador y Optimizador de Satisfactory

Prototipo de escritorio ultraligero escrito en **Rust + `egui`/`eframe`** pensado para ejecutarse en segundo plano mientras juegas a Satisfactory sin consumir RAM ni GPU extra (sin repintado continuo en reposo).

## Características del prototipo
- **Cuadrícula real de cimientos (`8×8 m`)**: cada bloque `F(x, y)` representa 1 cimiento estándar del juego, con subcuadrícula de `2 m` al hacer zoom.
- **Edificios con dimensiones reales (Satisfactory 1.0)**: Miner Mk.1, Fundidor, Fundición, Constructor, Ensambladora, Divisor, Unión, Contenedor, Quemador de Biomasa y Poste Eléctrico Mk.1, con puertos de entrada (verde) y salida (naranja).
- **Auto-Optimizador de mini-fábricas**:
  - Elige las **salidas objetivo** (`/min`), las **construcciones que tienes desbloqueadas**, la **pureza de nodo**, tu **cinta máxima** y si quieres **underclocking simétrico** (mínimo consumo en MW).
  - Calcula automáticamente las máquinas, porcentajes de reloj, divisores/uniones y genera un plano completo sin solapamientos listo para copiar al juego.
- **Inspector, Balance Neto y Lista de Materiales (BOM)** en tiempo real.
- **Guardado y carga local** en `blueprints/*.json`.

## Atajos de teclado
- `V`: Herramienta Seleccionar / Mover edificios
- `F`: Pintar / borrar cimientos `8×8 m` (clic izq. coloca, clic der. borra)
- `B`: Colocar edificio (clic der. o `R` rota 90°)
- `C`: Trazar cinta (clic izq. añade puntos con imán a puertos; clic der. finaliza)
- `R`: Rotar 90° el edificio seleccionado o el que vas a construir
- `Supr` / `Backspace`: Eliminar edificio o cinta seleccionada
- **Rueda del ratón**: Zoom hacia el cursor
- **Botón central** (o clic derecho arrastrando en modo Seleccionar): Mover la cámara

## Ejecutar / Compilar
```powershell
cargo test
cargo run --release
```
El binario optimizado queda en `target/release/satisfactory-planner.exe`.
