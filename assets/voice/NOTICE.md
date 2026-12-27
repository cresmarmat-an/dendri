# Dendri's voice and hearing

Dendri speaks and listens with parts made by others, each under its own license.

- **Kokoro-82M** speech model and its stock voices, by hexgrad, under the Apache License 2.0. Dendri's default voice is a blend of two of these voices; the others are the stock voices as they are. fetch.py packs the model's weights into 8 bits. The ONNX export comes from the kokoro-onnx project (MIT).
- **misaki** pronunciation dictionaries (`us_gold.json`, `us_silver.json`, `gb_gold.json`, `gb_silver.json`), by hexgrad, under the Apache License 2.0, with a few entries removed. Dendri's text-to-phoneme rules follow misaki's.
- **Whisper base** speech recognition model, by OpenAI, under the MIT License, in the ONNX export of the sherpa-onnx project (Apache License 2.0). Dendri stores its word table at half precision.
- **ONNX Runtime**, by Microsoft, under the MIT License (`onnxruntime-LICENSE.txt`), which runs the model.
