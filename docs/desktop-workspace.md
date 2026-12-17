# Desktop workspace integration

> Earlier implementation notes. Current navigation, implemented actions and acceptance boundaries are maintained in [desktop workflows](desktop-workflows.md).

This working branch combines the native app workspace with the multiple-source CLI. It is not a release and does not replace an installed Relay instance.

- Sources & nodes: import separate named local subscription files, replace a single source file, and save a node preference. Preference is not observed routing state. Multiple-source URLs and automatic refresh are not available in this branch.
- Rules: save app selections and show the domain-rule workspace. Domain rules are read-only; this branch does not change browser or system routing.
- Connections & logs: session action feedback only. Live engine connections and rates are unavailable; no fixed zero rates or connection claims.
- Scope: native Rune foreground window, native tray as supplementary access, existing preview identity retained. Development-only `preview` scenes use synthetic data.
