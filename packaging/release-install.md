## Installing

The easiest way is the Microsoft Store: search for **Dendri** there. Or run this in PowerShell, which downloads this release, checks it and puts Dendri in the Start menu; run it again to update:

```powershell
irm https://raw.githubusercontent.com/cresmarmat-an/dendri/main/packaging/install.ps1 | iex
```

Or download `dendri-windows-x64.zip`, extract it, keep `dendri.exe`, `dendri-bridge.exe` and the `voice` folder together and run `dendri.exe`. The `voice` folder holds Dendri's own offline voices; without it Dendri speaks with a Windows voice. If Windows SmartScreen warns on the first start, choose More info, then Run anyway.

The `.msix` file is the Microsoft Store upload. It is unsigned until the Store signs it, so Windows will not install it from a double-click.
