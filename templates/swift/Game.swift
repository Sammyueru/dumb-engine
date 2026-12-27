// Swift game code. The SDK is compiled into the same module, so there is nothing to import.

struct Pulse: Component {
    var speed: Float = 2
    var amount: Float = 0.15
}

func setup(_ app: App) {
    app.register(Pulse.self)
    app.system("pulse") { world in
        let t = Float(world.elapsed)
        world.each(Transform.self, reading: Pulse.self) { _, transform, pulse in
            transform.scale = .one * (1 + wave(t * pulse.speed) * pulse.amount)
        }
    }
}

/// A smooth wave between -1 and 1 that repeats every two units.
func wave(_ x: Float) -> Float {
    let p = abs((x - 2 * (x / 2).rounded(.down)) - 1)
    return p * p * (3 - 2 * p) * 2 - 1
}
