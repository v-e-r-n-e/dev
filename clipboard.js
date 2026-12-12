ObjC.import('AppKit')
const board = $.NSPasteboard.generalPasteboard
let image = board.dataForType($.NSPasteboardTypePNG)
if (!image.js) {
    const tiff = board.dataForType($.NSPasteboardTypeTIFF)
    if (tiff.js) {
        const rep = $.NSBitmapImageRep.imageRepWithData(tiff)
        image = rep.representationUsingTypeProperties($.NSBitmapImageFileTypePNG, $({}))
    }
}
if (image.js) $.NSFileHandle.fileHandleWithStandardOutput.writeData(image)
