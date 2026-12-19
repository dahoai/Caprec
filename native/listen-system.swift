import CoreMedia
import Foundation
import ScreenCaptureKit

// Capture desktop audio only. No video output is registered.
final class AudioOutput: NSObject, SCStreamOutput, SCStreamDelegate {
    func stream(_ stream: SCStream, didStopWithError error: Error) {
        FileHandle.standardError.write(Data("\(error)\n".utf8))
        exit(1)
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .audio, sample.isValid,
              let format = sample.formatDescription?.audioStreamBasicDescription,
              format.mSampleRate == 16_000, format.mChannelsPerFrame == 1,
              format.mBitsPerChannel == 32, format.mFormatFlags & kAudioFormatFlagIsFloat != 0,
              let block = sample.dataBuffer else { return }

        var floats = [Float](repeating: 0, count: sample.numSamples)
        let result = floats.withUnsafeMutableBytes {
            CMBlockBufferCopyDataBytes(block, atOffset: 0, dataLength: $0.count, destination: $0.baseAddress!)
        }
        guard result == noErr else { return }
        let pcm = floats.map { value -> Int16 in
            guard value.isFinite else { return 0 }
            return Int16(max(-1, min(1, value)) * 32767).littleEndian
        }
        FileHandle.standardOutput.write(pcm.withUnsafeBytes { Data($0) })
    }
}

@main struct ListenSystem {
    static func main() async {
        do {
            let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
            guard let display = content.displays.first else { exit(1) }
            let filter = SCContentFilter(display: display, excludingWindows: [])
            let config = SCStreamConfiguration()
            config.capturesAudio = true
            config.excludesCurrentProcessAudio = true
            config.sampleRate = 16_000
            config.channelCount = 1
            config.width = 2
            config.height = 2
            config.minimumFrameInterval = CMTime(value: 1, timescale: 1)
            let output = AudioOutput()
            let stream = SCStream(filter: filter, configuration: config, delegate: output)
            try stream.addStreamOutput(output, type: .audio, sampleHandlerQueue: DispatchQueue(label: "caprec.listen.system"))
            try await stream.startCapture()
            // Keep the stream alive until the parent closes the control pipe.
            _ = FileHandle.standardInput.readDataToEndOfFile()
            try await stream.stopCapture()
        } catch {
            FileHandle.standardError.write(Data("\(error)\n".utf8))
            exit(1)
        }
    }
}
