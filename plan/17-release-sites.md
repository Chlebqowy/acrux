# 17 Releases and websites

**Don't release Meissa in this part** (user): no Meissa packages in releases (the tagged release workflow builds
them today, so leave them out) and don't deploy `meissa/site/`.

1. AI disclaimer on the Acrux and Meissa websites: TODO in `site/index.html:15`, text from the `agy-pocket` site.
   Then deploy `site/` (ask the user where).
2. `4.0.0`, `4.1.0` and `4.2.0` were tagged without `-b`, but `AGENTS.md` says to keep it until 1.0.0 and to update
   old tags. Ask before changing tags that are already pushed or released.
3. When 1.0.0 is close: publish a 1.0.0 prerelease, not a "last beta". There will be many prereleases, so none of
   them says it is the last one. Updaters treat 1.0.0 as older than the betas, so explain how to switch. [codex 01a23d50]
4. Later: openSUSE Build Service packages. [codex 01a24c8e]
Also show screenshots of more features on the sites, such as the built-in terminal, app mode with docs, etc. 
Create 1.0.0-pre after this
5. The packaged updates (`packaging/`: Inno Setup, `.pkg`, `.deb`, RPM) should run `acrux-ai --restart` after
   installing, as `install.ps1` / `install.sh` do. Inno Setup also has to replace the running `.exe`.
