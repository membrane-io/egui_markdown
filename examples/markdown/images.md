# Images

A markdown image:

![Ferris the crab](https://raw.githubusercontent.com/emilk/egui/main/crates/egui/assets/ferris.png)

An HTML image with a width:

<img src="https://raw.githubusercontent.com/emilk/egui/main/crates/egui/assets/ferris.png" width="120">

An image in a link:

[![Ferris, a link to the egui repository](https://raw.githubusercontent.com/emilk/egui/main/crates/egui/assets/ferris.png)](https://github.com/emilk/egui)

**Load** loads each image. **Link** shows a link to each image instead, and **Text** shows its alt text as
plain text, which suits untrusted text such as the reply of an agent. An image in a link stays a link to the
href of that link.
