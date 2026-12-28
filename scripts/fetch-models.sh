#!/bin/sh
# Mengunduh dua model wajah dari OpenCV Zoo dan mencocokkan hash-nya.
#   YuNet (MIT) mencari wajah, SFace (Apache 2.0) mengenalinya
set -eu
mkdir -p "$(dirname "$0")/../models" && cd "$(dirname "$0")/../models"
get() { # berkas path sha256
    if echo "$3  $1" | sha256sum -c --status 2>/dev/null; then return; fi
    curl -fsSL --retry 3 -o "$1.part" "https://media.githubusercontent.com/media/opencv/opencv_zoo/main/models/$2"
    echo "$3  $1.part" | sha256sum -c --quiet
    mv "$1.part" "$1"
}
get yunet.onnx face_detection_yunet/face_detection_yunet_2026may.onnx ebafce4e3c118d6554634be5c27ab333b4c047a9a8c3faf1d7cf93101c22f0f0
get sface.onnx face_recognition_sface/face_recognition_sface_2021dec.onnx 0ba9fbfa01b5270c96627c4ef784da859931e02f04419c829e83484087c34e79
