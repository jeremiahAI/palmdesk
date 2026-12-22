package me.saffer.sill.android.files

import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import java.math.BigInteger
import java.nio.ByteBuffer
import java.nio.charset.CodingErrorAction

// Files and photos between a device and the Mac (Sources/StreamProtocol/Files.swift, docs/files-plan.md §5):
// kind 34 carries a file's bytes (FileChunk), kind 49 everything else (FileTransfer). A device sends either
// only to a host whose window list says `files` 1 or more, on a session whose kind 16 says `sessionPaired`; a
// host sends either only to a device whose hello says `files`. Pure: no Android types, tested on the JVM.
//
// Sizes and offsets, UInt64 on the wire, are Longs here: a value past Long.MAX_VALUE reads as Long.MAX_VALUE,
// which every rule refuses as Swift's UInt64 would (more than FilePolicy.MAX_BYTES, past any file's end).

/**
 * A part of one file of an accepted transfer (kind 34, either way), byte for byte as Files.swift: the file's
 * id (UInt32 BE), its name (UInt16 BE length, then UTF-8; sent empty), its whole size and this part's offset
 * (UInt64 BE each), then the bytes.
 */
object FileChunk {
    /** The most a receiver takes in one part: a larger part ends its transfer `damaged`. */
    const val MAX_BYTES = 512 * 1024
    /** The fixed bytes around the name. */
    const val HEADER_BYTES = 22

    class Part(val id: Long, val name: String, val total: Long, val offset: Long, val bytes: ByteArray)

    fun pack(id: Long, name: String = "", total: Long, offset: Long, bytes: ByteArray, from: Int = 0, count: Int = bytes.size): ByteArray {
        val n = utf8Prefix(name, 1024)
        val b = ByteBuffer.allocate(HEADER_BYTES + n.size + count)
        b.putInt(id.toInt())
        b.putShort(n.size.toShort())
        b.put(n)
        b.putLong(total)
        b.putLong(offset)
        b.put(bytes, from, count)
        return b.array()
    }

    fun unpack(d: ByteArray): Part? {
        if (d.size < 6) return null
        val b = ByteBuffer.wrap(d)
        val id = b.getInt(0).toLong() and 0xFFFFFFFFL
        val n = b.getShort(4).toInt() and 0xFFFF
        if (d.size < 6 + n + 16) return null
        val name = strictUtf8(d, 6, n) ?: return null
        val total = unsigned(b.getLong(6 + n))
        val offset = unsigned(b.getLong(14 + n))
        return Part(id, name, total, offset, d.copyOfRange(HEADER_BYTES + n, d.size))
    }

    /** A UInt64 read as a Long: past Long.MAX_VALUE, Long.MAX_VALUE. */
    private fun unsigned(v: Long): Long = if (v < 0) Long.MAX_VALUE else v

    /** Swift's `Data(name.utf8.prefix(1024))`: the first bytes, even mid-character. */
    private fun utf8Prefix(s: String, max: Int): ByteArray {
        val all = s.toByteArray(Charsets.UTF_8)
        return if (all.size <= max) all else all.copyOf(max)
    }
}

internal fun strictUtf8(d: ByteArray, from: Int, count: Int): String? = runCatching {
    Charsets.UTF_8.newDecoder().onMalformedInput(CodingErrorAction.REPORT).onUnmappableCharacter(CodingErrorAction.REPORT)
        .decode(ByteBuffer.wrap(d, from, count)).toString()
}.getOrNull()

/** What a kind 49 does. On the wire a string: an op this build does not know is ignored. */
enum class FileOp(val wire: String) {
    OFFER("offer"), ANSWER("answer"), ACK("ack"), END("end"), DONE("done"), CANCEL("cancel"), PICK("pick");

    companion object {
        fun of(s: String?): FileOp? = entries.firstOrNull { it.wire == s }
    }
}

/** Why a transfer is refused or stopped. On the wire a string: one this build does not know is shown by `message`. */
enum class FileReason(val wire: String) {
    OFF("off"), NOT_PAIRED("notPaired"), LOCKED("locked"), BUSY("busy"), TOO_MANY("tooMany"), TOO_BIG("tooBig"),
    NO_ROOM("noRoom"), RATE("rate"), DECLINED("declined"), NO_ANSWER("noAnswer"), STALLED("stalled"), DAMAGED("damaged"),
    LOST("lost"), CANT_SAVE("cantSave"), CANT_READ("cantRead"), NOTHING_CHOSEN("nothingChosen"), BACKGROUND("background"),
    CANCELLED("cancelled");

    companion object {
        fun of(s: String?): FileReason? = entries.firstOrNull { it.wire == s }
    }
}

/**
 * Kind 49, both ways: one JSON shape for every message of a transfer but its bytes (Files.swift's
 * FileTransfer, its field names exactly). `op` says which; every other field optional and left out when nil.
 */
data class FileTransfer(
    val op: String,
    /** Random, chosen by whoever offers (for a pick, by the device). UInt32. */
    val transfer: Long? = null,
    val files: List<File>? = null,
    val drop: Point? = null,
    /** Mac → device: these answer the device's own pick. */
    val asked: Boolean? = null,
    val accept: Boolean? = null,
    val file: Long? = null,
    val offset: Long? = null,
    /** base64url (unpadded) of the file's SHA-256. */
    val sha256: String? = null,
    val kept: List<String>? = null,
    /** Where the files are, in the receiver's words. */
    val place: String? = null,
    val droppedInto: String? = null,
    val dropRefused: String? = null,
    val reason: String? = null,
    /** The sender's own words for `reason`, shown cleaned when the reader does not know it. */
    val message: String? = null,
) {
    /** One file of an offer: its id (UInt32, kind 34's), its name as the sender has it, its exact size, its type (informational). */
    data class File(val id: Long, val name: String, val size: Long, val type: String? = null)

    /** Where a device's finger let go, as fractions of the picture. */
    data class Point(val x: Double, val y: Double)

    val knownOp: FileOp? get() = FileOp.of(op)
    val knownReason: FileReason? get() = FileReason.of(reason)

    /**
     * Its JSON as Swift's JSONEncoder writes this struct: the fields in their declared order, nil ones left
     * out, `/` written `\/`. Nil when over `MAX_PAYLOAD` (never sent).
     */
    val payload: ByteArray?
        get() {
            val data = json().toByteArray(Charsets.UTF_8)
            return if (data.isEmpty() || data.size > MAX_PAYLOAD) null else data
        }

    fun json(): String {
        val out = StringBuilder("{")
        var first = true
        fun key(k: String) { if (!first) out.append(','); first = false; quote(out, k); out.append(':') }
        key("op"); quote(out, op)
        transfer?.let { key("transfer"); out.append(it) }
        files?.let { fs ->
            key("files"); out.append('[')
            fs.forEachIndexed { i, f ->
                if (i > 0) out.append(',')
                out.append("{\"id\":").append(f.id).append(",\"name\":"); quote(out, f.name)
                out.append(",\"size\":").append(f.size)
                f.type?.let { out.append(",\"type\":"); quote(out, it) }
                out.append('}')
            }
            out.append(']')
        }
        drop?.let { key("drop"); out.append("{\"x\":").append(number(it.x)).append(",\"y\":").append(number(it.y)).append('}') }
        asked?.let { key("asked"); out.append(it) }
        accept?.let { key("accept"); out.append(it) }
        file?.let { key("file"); out.append(it) }
        offset?.let { key("offset"); out.append(it) }
        sha256?.let { key("sha256"); quote(out, it) }
        kept?.let { k -> key("kept"); out.append('['); k.forEachIndexed { i, s -> if (i > 0) out.append(','); quote(out, s) }; out.append(']') }
        place?.let { key("place"); quote(out, it) }
        droppedInto?.let { key("droppedInto"); quote(out, it) }
        dropRefused?.let { key("dropRefused"); quote(out, it) }
        reason?.let { key("reason"); quote(out, it) }
        message?.let { key("message"); quote(out, it) }
        return out.append('}').toString()
    }

    companion object {
        /** The most a kind 49's JSON may be, either way. */
        const val MAX_PAYLOAD = 512 * 1024
        private const val UINT32_MAX = 0xFFFFFFFFL

        fun offer(transfer: Long, files: List<File>, drop: Point? = null, asked: Boolean? = null) =
            FileTransfer(FileOp.OFFER.wire, transfer = transfer, files = files, drop = drop, asked = asked)
        fun accepted(transfer: Long) = FileTransfer(FileOp.ANSWER.wire, transfer = transfer, accept = true)
        fun refused(transfer: Long, reason: FileReason, message: String? = null) =
            FileTransfer(FileOp.ANSWER.wire, transfer = transfer, accept = false, reason = reason.wire, message = message)
        fun ack(transfer: Long, file: Long, offset: Long) = FileTransfer(FileOp.ACK.wire, transfer = transfer, file = file, offset = offset)
        fun end(transfer: Long, file: Long, sha256: String) = FileTransfer(FileOp.END.wire, transfer = transfer, file = file, sha256 = sha256)
        fun done(transfer: Long, kept: List<String>, place: String, droppedInto: String? = null, dropRefused: String? = null) =
            FileTransfer(FileOp.DONE.wire, transfer = transfer, kept = kept, place = place, droppedInto = droppedInto, dropRefused = dropRefused)
        fun cancel(transfer: Long, reason: FileReason, message: String? = null) =
            FileTransfer(FileOp.CANCEL.wire, transfer = transfer, reason = reason.wire, message = message)
        fun pick(transfer: Long) = FileTransfer(FileOp.PICK.wire, transfer = transfer)

        /**
         * A kind 49's JSON as Swift's JSONDecoder takes it: nil when over `MAX_PAYLOAD`, not one object in valid
         * UTF-8, without a string `op`, or any field of the wrong type (an id that is no UInt32, a size that is no
         * whole number at or above 0). Unknown keys are ignored.
         */
        fun parse(payload: ByteArray): FileTransfer? {
            if (payload.size > MAX_PAYLOAD) return null
            return runCatching {
                val s = strictUtf8(payload, 0, payload.size) ?: return null
                val tokens = JSONTokener(s)
                val o = tokens.nextValue() as? JSONObject ?: return null
                if (tokens.nextClean() != 0.toChar()) return null
                val op = o.opt("op") as? String ?: return null
                FileTransfer(
                    op = op,
                    transfer = uint32(o, "transfer"),
                    files = (field(o, "files"))?.let { a ->
                        val arr = a as? JSONArray ?: throw Bad()
                        (0 until arr.length()).map { i ->
                            val f = arr.get(i) as? JSONObject ?: throw Bad()
                            File(
                                id = uint32(f, "id") ?: throw Bad(),
                                name = f.opt("name") as? String ?: throw Bad(),
                                size = uint64(f, "size") ?: throw Bad(),
                                type = string(f, "type"),
                            )
                        }
                    },
                    drop = field(o, "drop")?.let { d ->
                        val p = d as? JSONObject ?: throw Bad()
                        Point(double(p, "x") ?: throw Bad(), double(p, "y") ?: throw Bad())
                    },
                    asked = bool(o, "asked"),
                    accept = bool(o, "accept"),
                    file = uint32(o, "file"),
                    offset = uint64(o, "offset"),
                    sha256 = string(o, "sha256"),
                    kept = field(o, "kept")?.let { k ->
                        val arr = k as? JSONArray ?: throw Bad()
                        (0 until arr.length()).map { arr.get(it) as? String ?: throw Bad() }
                    },
                    place = string(o, "place"),
                    droppedInto = string(o, "droppedInto"),
                    dropRefused = string(o, "dropRefused"),
                    reason = string(o, "reason"),
                    message = string(o, "message"),
                )
            }.getOrNull()
        }

        private class Bad : RuntimeException()

        private fun field(o: JSONObject, k: String): Any? = if (o.has(k) && !o.isNull(k)) o.get(k) else null
        private fun string(o: JSONObject, k: String): String? = field(o, k)?.let { it as? String ?: throw Bad() }
        private fun bool(o: JSONObject, k: String): Boolean? = field(o, k)?.let { it as? Boolean ?: throw Bad() }
        private fun double(o: JSONObject, k: String): Double? = field(o, k)?.let { (it as? Number)?.toDouble() ?: throw Bad() }

        /** A whole number, as JSONDecoder takes one for an integer field (2.0 is one, 2.5 is not). */
        private fun whole(v: Any): BigInteger = when (v) {
            is Int -> BigInteger.valueOf(v.toLong())
            is Long -> BigInteger.valueOf(v)
            is BigInteger -> v
            is java.math.BigDecimal -> v.toBigIntegerExact()
            is Number -> {
                val d = v.toDouble()
                if (d.isNaN() || d.isInfinite() || d != Math.floor(d)) throw Bad()
                java.math.BigDecimal(d).toBigIntegerExact()
            }
            else -> throw Bad()
        }

        private fun uint32(o: JSONObject, k: String): Long? = field(o, k)?.let {
            val n = whole(it)
            if (n.signum() < 0 || n > BigInteger.valueOf(UINT32_MAX)) throw Bad()
            n.toLong()
        }

        private val UINT64_MAX = BigInteger.ONE.shiftLeft(64) - BigInteger.ONE
        private fun uint64(o: JSONObject, k: String): Long? = field(o, k)?.let {
            val n = whole(it)
            if (n.signum() < 0 || n > UINT64_MAX) throw Bad()
            if (n > BigInteger.valueOf(Long.MAX_VALUE)) Long.MAX_VALUE else n.toLong()
        }

        /** A double as Swift writes one: whole ones without ".0". */
        private fun number(d: Double): String =
            if (d.isFinite() && d == Math.floor(d) && Math.abs(d) < 1e15) d.toLong().toString() else d.toString()

        /** A JSON string as Swift's JSONEncoder writes it: `"`, `\`, `/` and control characters escaped, the rest as is. */
        internal fun quote(out: StringBuilder, s: String) {
            out.append('"')
            for (c in s) {
                when (c) {
                    '"' -> out.append("\\\"")
                    '\\' -> out.append("\\\\")
                    '/' -> out.append("\\/")
                    '\n' -> out.append("\\n")
                    '\r' -> out.append("\\r")
                    '\t' -> out.append("\\t")
                    '\b' -> out.append("\\b")
                    '\u000C' -> out.append("\\f")
                    else -> if (c.code < 0x20) out.append(String.format("\\u%04x", c.code)) else out.append(c)
                }
            }
            out.append('"')
        }
    }
}

/** URL-safe base64 without padding (RemoteIdentity.swift's Base64URL): a file's SHA-256 on the wire. */
object Base64URL {
    fun encode(data: ByteArray): String = java.util.Base64.getUrlEncoder().withoutPadding().encodeToString(data)

    /** Nil for anything but the alphabet, a length no encoding has, or one that does not encode back the same. */
    fun decode(text: String): ByteArray? {
        if (!text.all { it in 'A'..'Z' || it in 'a'..'z' || it in '0'..'9' || it == '-' || it == '_' } || text.length % 4 == 1) return null
        val d = runCatching { java.util.Base64.getUrlDecoder().decode(text) }.getOrNull() ?: return null
        return if (encode(d) == text) d else null
    }
}
