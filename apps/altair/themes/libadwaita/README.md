# Bundled Sweet and Space-dark overlays

Altair applies these color overlays only while its Appearance → Theme setting
is **System**. It selects the overlay from GNOME's current `gtk-theme` name and
light/dark color scheme, and reloads when either changes.

Layout:

```text
themes/libadwaita/<theme-variant>/light.css
themes/libadwaita/<theme-variant>/dark.css
```

A user can override a bundled variant by placing a CSS file at:

```text
~/.local/share/themes/<gtk-theme>/libadwaita/light.css
~/.local/share/themes/<gtk-theme>/libadwaita/dark.css
```

The files are generated from the Sweet and Space-dark GTK4 theme palettes.
