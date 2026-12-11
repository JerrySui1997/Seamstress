from texture_workshop import run_effect
from PIL import Image

def warm_paint(context):
    source = context.image().convert("RGBA")
    red, green, blue, alpha = source.split()
    warmth = max(-0.5, min(0.5, float(context.parameters.get("warmth", 0.15))))
    red = red.point(lambda value: round(max(0, min(255, value * (1 + warmth)))))
    blue = blue.point(lambda value: round(max(0, min(255, value * (1 - warmth)))))
    context.save_image(Image.merge("RGBA", (red, green, blue, alpha)))

if __name__ == "__main__":
    run_effect(warm_paint)
