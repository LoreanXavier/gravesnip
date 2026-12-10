# Decisions

One line per decision, newest at the bottom.

- Toolchain: the machine default is the GNU toolchain. The project pins stable MSVC through rust-toolchain.toml and leaves the global default alone.
- Hardware gap: one 2560x1440 monitor at 100 percent. Mixed DPI, hot-plug and the 4K clipboard budget cannot be measured on real hardware here; these are simulated where possible and logged per test.
- zword: optional per the plan ("and/or"). REA (connected MCP server) and Ghidra are used instead unless a gap appears.
